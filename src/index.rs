//! Reads crates from the crates.io sparse index, <https://index.crates.io>:
//! the CDN-served files Cargo resolves dependencies from. Each crate has one
//! file, with a JSON line per published version giving its requirements,
//! whether it's yanked and when it was published.
//!
//! Files are kept in a cache folder. One younger than [`FRESH_FOR`] is used as
//! is (the CDN itself caches them for as long); an older one is revalidated
//! with its `ETag`, which costs a request but no download when the crate
//! hasn't changed.

use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

/// The crates.io sparse index.
const INDEX_URL: &str = "https://index.crates.io";

/// How long a cached file is used without asking the index whether it has
/// changed: the CDN's own `max-age`.
const FRESH_FOR: Duration = Duration::from_secs(600);

/// How many crates are fetched at once.
const JOBS: usize = 16;

/// How many times a request is tried before giving up.
const ATTEMPTS: u32 = 5;

/// A published version of a crate: a line of its index file.
#[derive(Deserialize, Debug)]
pub struct IndexVersion {
    pub vers: String,
    #[serde(default)]
    pub deps: Vec<IndexDependency>,
    #[serde(default)]
    pub yanked: bool,
    /// When it was published, as `YYYY-MM-DDTHH:MM:SSZ`.
    pub pubtime: Option<String>,
}

/// A requirement a version has.
#[derive(Deserialize, Debug)]
pub struct IndexDependency {
    /// The name the dependent uses for it, which is the crate's name unless
    /// it's renamed.
    pub name: String,
    pub req: String,
    /// The crate's name, when it's renamed.
    pub package: Option<String>,
    /// The registry it comes from, when that isn't this one.
    pub registry: Option<String>,
}

impl IndexDependency {
    /// The name of the crate it requires.
    pub fn crate_name(&self) -> &str {
        self.package.as_deref().unwrap_or(&self.name)
    }
}

/// A crate's versions, or `None` if the index has no such crate.
pub type Versions = Option<Vec<IndexVersion>>;

pub struct Index {
    client: Client,
    cache: Option<PathBuf>,
}

impl Index {
    /// An index client keeping files in `cache`, if given.
    pub fn new(cache: Option<PathBuf>) -> Self {
        let client = Client::builder()
            .user_agent("cargo-maintained (github.com/JonathanWoollett-Light/cargo-maintained)")
            .timeout(Duration::from_secs(60))
            .build()
            .expect("Failed to create the HTTP client");
        Self { client, cache }
    }

    /// Fetches the crates in `names`, [`JOBS`] at a time, calling `done` as
    /// each finishes.
    ///
    /// # Panics
    ///
    /// If a crate can't be fetched after [`ATTEMPTS`] tries.
    pub fn get_many(&self, names: &[String], done: impl Fn() + Sync) -> HashMap<String, Versions> {
        let next = AtomicUsize::new(0);
        let results = Mutex::new(HashMap::with_capacity(names.len()));
        std::thread::scope(|scope| {
            for _ in 0..JOBS.min(names.len()) {
                scope.spawn(|| {
                    while let Some(name) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let versions =
                            with_retries(&format!("Fetching {name} from the index"), || {
                                self.get(name)
                            });
                        results.lock().unwrap().insert(name.clone(), versions);
                        done();
                    }
                });
            }
        });
        results.into_inner().unwrap()
    }

    /// The crate's versions, from the cache while it's fresh.
    fn get(&self, name: &str) -> Result<Versions, String> {
        let path = index_path(name);
        let cached = self.cache.as_ref().map(|cache| cache.join(&path));
        let (etag, body) =
            cached
                .as_deref()
                .and_then(read_cached)
                .map_or((None, None), |(etag, body, fresh)| {
                    if fresh {
                        (None, Some(body))
                    } else {
                        (Some(etag), Some(body))
                    }
                });
        if let (None, Some(body)) = (&etag, &body) {
            return Ok(Some(parse(body)));
        }

        let mut request = self.client.get(format!("{INDEX_URL}/{path}"));
        if let Some(etag) = etag.as_deref().filter(|etag| !etag.is_empty()) {
            request = request.header(IF_NONE_MATCH, etag);
        }
        let response = request.send().map_err(|e| e.to_string())?;
        match response.status() {
            StatusCode::NOT_MODIFIED => {
                let body = body.ok_or("the index said not modified, but nothing is cached")?;
                if let Some(cached) = &cached {
                    // Fresh again: the index says it hasn't changed.
                    if let Ok(file) = std::fs::File::options().append(true).open(cached) {
                        let _ = file.set_modified(SystemTime::now());
                    }
                }
                Ok(Some(parse(&body)))
            }
            // Unpublished, or never published (or a crate the index files
            // under another name).
            StatusCode::NOT_FOUND => Ok(None),
            status if status.is_success() => {
                let etag = response
                    .headers()
                    .get(ETAG)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                let body = response.text().map_err(|e| e.to_string())?;
                if let Some(cached) = &cached {
                    write_cached(cached, &etag, &body);
                }
                Ok(Some(parse(&body)))
            }
            status => Err(format!("the index answered {status}")),
        }
    }
}

/// The default cache folder: `cargo-maintained` in the platform's user cache
/// folder.
pub fn default_cache_dir() -> Option<PathBuf> {
    let env = |var| {
        std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        env("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|home| home.join("Library").join("Caches"))
    } else {
        env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|home| home.join(".cache")))
    }?;
    Some(base.join("cargo-maintained").join("index"))
}

/// Where the index keeps a crate's file: `1/a`, `2/ab`, `3/a/abc`, or
/// `ab/cd/abcd…` for longer names, all lowercase.
fn index_path(name: &str) -> String {
    let name = name.to_lowercase();
    match name.len() {
        1 => format!("1/{name}"),
        2 => format!("2/{name}"),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

/// An index file's versions. A line that doesn't parse is skipped.
fn parse(body: &str) -> Vec<IndexVersion> {
    body.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// A cached file's `ETag`, contents and whether it's fresh. The `ETag` is
/// its first line.
fn read_cached(path: &Path) -> Option<(String, String, bool)> {
    let contents = std::fs::read_to_string(path).ok()?;
    let (etag, body) = contents.split_once('\n')?;
    let fresh = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age < FRESH_FOR);
    Some((etag.to_owned(), body.to_owned(), fresh))
}

/// Caches a file, writing it beside its place and moving it there, so that
/// another process never reads half of it. A failure only loses the cache.
fn write_cached(path: &Path, etag: &str, body: &str) {
    let Some(parent) = path.parent() else {
        return;
    };
    let temporary = parent.join(format!(
        ".{}.{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let written = std::fs::create_dir_all(parent)
        .and_then(|()| std::fs::write(&temporary, format!("{etag}\n{body}")))
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
}

/// Runs a request, retrying with backoff when it fails.
fn with_retries<T, E: Display>(what: &str, mut request: impl FnMut() -> Result<T, E>) -> T {
    let mut delay = Duration::from_secs(1);
    for attempt in 1.. {
        match request() {
            Ok(value) => return value,
            Err(err) if attempt < ATTEMPTS => {
                eprintln!("{what} failed ({err}), retrying in {delay:?}");
                std::thread::sleep(delay);
                delay *= 4;
            }
            Err(err) => panic!("{what} failed {ATTEMPTS} times: {err}"),
        }
    }
    unreachable!()
}

/// Seconds since the Unix epoch of a `pubtime`: `YYYY-MM-DDTHH:MM:SSZ`.
pub fn parse_pubtime(pubtime: &str) -> Option<i64> {
    let bytes = pubtime.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return None;
    }
    let field = |range: std::ops::Range<usize>| pubtime.get(range)?.parse::<i64>().ok();
    let days = days_from_civil(field(0..4)?, field(5..7)?, field(8..10)?);
    Some(days * 86_400 + field(11..13)? * 3600 + field(14..16)? * 60 + field(17..19)?)
}

/// Days from 1970-01-01 to a date in the proleptic Gregorian calendar
/// (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_paths() {
        assert_eq!(index_path("a"), "1/a");
        assert_eq!(index_path("cc"), "2/cc");
        assert_eq!(index_path("syn"), "3/s/syn");
        assert_eq!(index_path("Serde"), "se/rd/serde");
        assert_eq!(index_path("proc-macro2"), "pr/oc/proc-macro2");
    }

    #[test]
    fn pubtimes() {
        assert_eq!(parse_pubtime("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_pubtime("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(parse_pubtime("2014-12-05T20:20:39Z"), Some(1_417_810_839));
        assert_eq!(parse_pubtime("2014-12-05 20:20:39"), None);
        assert_eq!(parse_pubtime(""), None);
    }

    #[test]
    fn parses_index_lines() {
        let body = concat!(
            r#"{"name":"a","vers":"1.0.0","deps":[],"cksum":"x","features":{},"yanked":true}"#,
            "\n",
            r#"{"name":"a","vers":"1.1.0","deps":[{"name":"b2","req":"^2","features":[],"optional":false,"default_features":true,"target":null,"kind":"normal","package":"b"}],"cksum":"x","features":{},"yanked":false,"pubtime":"2020-01-01T00:00:00Z"}"#,
            "\nnot json\n",
        );
        let versions = parse(body);
        assert_eq!(versions.len(), 2);
        assert!(versions[0].yanked);
        assert_eq!(versions[1].deps[0].crate_name(), "b");
        assert_eq!(versions[1].pubtime.as_deref(), Some("2020-01-01T00:00:00Z"));
    }
}
