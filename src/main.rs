#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

use cargo_metadata::{CargoOpt, MetadataCommand};
use clap::Parser;
use crates_io_api::SyncClient;
use indicatif::{ProgressBar, ProgressStyle};
use semver::{Version, VersionReq};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

/// Seconds in a day, to turn the gap between two publish times into days.
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;

/// How many times a crates.io request is tried before giving up.
const ATTEMPTS: u32 = 5;

#[derive(Parser, Debug)]
struct Args {
    /// Whether to include pre-release versions in the check.
    #[arg(long, default_value = "false")]
    prerelease: bool,
    /// Whether to hide the progress bar.
    #[arg(long, default_value = "false")]
    hidden: bool,
    /// Print the report as JSON.
    #[arg(long, default_value = "false")]
    json: bool,
    /// Path to the Cargo.toml of the crate or workspace to check.
    #[arg(long, value_name = "PATH")]
    manifest_path: Option<PathBuf>,
}

/// A published, unyanked version of a crate.
struct Release {
    version: Version,
    /// When it was published, in seconds since the Unix epoch.
    published: i64,
}

/// What crates.io knows about a crate's versions.
struct CrateVersions {
    /// Unyanked versions, oldest first.
    releases: Vec<Release>,
    /// The index into `releases` of the latest version.
    latest: usize,
}

impl CrateVersions {
    fn latest(&self) -> &Release {
        &self.releases[self.latest]
    }

    /// The newest unyanked version `req` allows, which is what Cargo picks
    /// for it.
    fn newest_matching(&self, req: &VersionReq) -> Option<&Release> {
        self.releases.iter().rev().find(|r| req.matches(&r.version))
    }

    /// How many releases came after `current`, up to and including the
    /// latest. Pre-releases count only when the latest is one.
    fn releases_since(&self, current: Option<&Version>) -> usize {
        let latest = &self.latest().version;
        self.releases
            .iter()
            .filter(|r| r.version <= *latest)
            .filter(|r| current.is_none_or(|c| r.version > *c))
            .filter(|r| r.version.pre.is_empty() || !latest.pre.is_empty())
            .count()
    }
}

/// A requirement one crate has on another that doesn't allow the latest
/// version.
#[derive(Serialize, Debug)]
struct Outdated {
    /// The crate with the requirement.
    dependent: String,
    /// The crate it requires.
    dependency: String,
    requirement: String,
    /// The newest version the requirement allows, if any is published.
    current: Option<String>,
    latest: String,
    /// Releases of `dependency` after `current`, up to the latest.
    versions_behind: usize,
    /// Days between publishing `current` and the latest.
    days_behind: i64,
}

#[derive(Serialize, Debug)]
struct Report {
    /// Packages in the dependency tree.
    packages: usize,
    /// Distinct crates some requirement holds back from their latest version.
    outdated_crates: usize,
    /// Crates with a requirement that holds a dependency back.
    offending_crates: BTreeSet<String>,
    /// Sum of `versions_behind` over `outdated`.
    versions_behind: usize,
    /// Sum of `days_behind` over `outdated`.
    days_behind: i64,
    outdated: Vec<Outdated>,
}

/// Runs a crates.io request, retrying with backoff when it fails.
fn with_retries<T>(what: &str, mut request: impl FnMut() -> Result<T, crates_io_api::Error>) -> T {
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

/// The crate's unyanked versions, or `None` if it has none we can use: no
/// release, and no pre-release either or `prerelease` is off.
fn get_versions(
    client: &SyncClient,
    package_name: &str,
    prerelease: bool,
) -> Option<CrateVersions> {
    let crate_response = with_retries(&format!("Getting crate {package_name}"), || {
        client.get_crate(package_name)
    });

    // Skip yanked versions and versions we can't parse.
    let mut releases = crate_response
        .versions
        .iter()
        .filter(|v| !v.yanked)
        .filter_map(|v| {
            Some(Release {
                version: Version::parse(&v.num).ok()?,
                published: v.created_at.timestamp(),
            })
        })
        .collect::<Vec<_>>();
    releases.sort_by(|a, b| a.version.cmp(&b.version));

    // The latest version that isn't a pre-release. If there isn't one, the
    // latest pre-release, if `prerelease` is on.
    let latest = releases
        .iter()
        .rposition(|r| r.version.pre.is_empty())
        .or_else(|| (prerelease && !releases.is_empty()).then(|| releases.len() - 1))?;
    Some(CrateVersions { releases, latest })
}

/// The requirements of the latest version of each crates.io package in
/// `packages` that don't allow their dependency's latest version.
fn find_outdated(
    client: &SyncClient,
    packages: Vec<cargo_metadata::Package>,
    prerelease: bool,
    pb: &ProgressBar,
) -> Vec<Outdated> {
    // Crate -> its versions.
    let mut versions_cache: HashMap<String, Option<CrateVersions>> = HashMap::new();
    // (Dependent, dependency, requirement) -> what it's missing. A crate can
    // list a dependency more than once (e.g. as a normal and a dev
    // dependency), which counts once.
    let mut outdated: BTreeMap<(String, String, String), Outdated> = BTreeMap::new();

    for package in packages {
        pb.inc(1);
        let package_name = package.name.to_string();
        let is_crates_io = package.source.is_some_and(|s| s.is_crates_io());
        if !is_crates_io {
            continue;
        }
        let package_latest = versions_cache
            .entry(package_name.clone())
            .or_insert_with(|| get_versions(client, &package_name, prerelease))
            .as_ref()
            .map(|v| v.latest().version.to_string());
        let Some(package_latest) = package_latest else {
            continue;
        };

        let deps = with_retries(
            &format!("Getting dependencies of {package_name} {package_latest}"),
            || client.crate_dependencies(&package_name, &package_latest),
        );

        for dep in deps {
            let Ok(req) = VersionReq::parse(&dep.req) else {
                continue;
            };
            let key = (package_name.clone(), dep.crate_id.clone(), dep.req.clone());
            if outdated.contains_key(&key) {
                continue;
            }
            let dependency = versions_cache
                .entry(dep.crate_id.clone())
                .or_insert_with(|| get_versions(client, &dep.crate_id, prerelease));
            let Some(dependency) = dependency else {
                continue;
            };
            let latest = dependency.latest();
            if req.matches(&latest.version) {
                continue;
            }
            let current = dependency.newest_matching(&req);
            outdated.insert(
                key,
                Outdated {
                    dependent: package_name.clone(),
                    dependency: dep.crate_id,
                    requirement: dep.req,
                    current: current.map(|c| c.version.to_string()),
                    latest: latest.version.to_string(),
                    versions_behind: dependency.releases_since(current.map(|c| &c.version)),
                    days_behind: current
                        .map_or(0, |c| (latest.published - c.published) / SECONDS_PER_DAY)
                        .max(0),
                },
            );
        }
    }
    outdated.into_values().collect()
}

impl Report {
    fn new(packages: usize, outdated: Vec<Outdated>) -> Self {
        Self {
            packages,
            outdated_crates: outdated
                .iter()
                .map(|o| &o.dependency)
                .collect::<BTreeSet<_>>()
                .len(),
            offending_crates: outdated.iter().map(|o| o.dependent.clone()).collect(),
            versions_behind: outdated.iter().map(|o| o.versions_behind).sum(),
            days_behind: outdated.iter().map(|o| o.days_behind).sum(),
            outdated,
        }
    }

    fn print_text(&self) {
        let packages = self.packages;
        if self.outdated.is_empty() {
            println!("All of the {packages} dependencies are up to date.");
            return;
        }
        println!("Some of the {packages} dependencies are not up to date.");
        println!(
            "There are {} offending crates.",
            self.offending_crates.len()
        );
        println!("The offending crates are {:?}", self.offending_crates);
        println!(
            "They hold back {} crates, by {} versions and {} days in total:",
            self.outdated_crates, self.versions_behind, self.days_behind
        );
        for o in &self.outdated {
            println!(
                "  {} requires {} {} ({}), {} versions and {} days behind {}",
                o.dependent,
                o.dependency,
                o.requirement,
                o.current.as_deref().unwrap_or("no published version"),
                o.versions_behind,
                o.days_behind,
                o.latest
            );
        }
    }
}

// TODO Add ability to specify strictness (e.g. latest major, or latest major-minor or latest major-minor-patch etc.)
fn main() -> ExitCode {
    let Args {
        prerelease,
        hidden,
        json,
        manifest_path,
    } = Args::parse();

    // Get metadata for current crate/workspace
    let mut command = MetadataCommand::new();
    command.features(CargoOpt::AllFeatures);
    if let Some(manifest_path) = manifest_path {
        command.manifest_path(manifest_path);
    } else {
        command.current_dir(std::env::current_dir().unwrap());
    }
    let metadata = command.exec().expect("Failed to read cargo metadata");

    let client = SyncClient::new(
        "cargo-maintained (github.com/JonathanWoollett-Light/cargo-maintained)",
        Duration::from_millis(100),
    )
    .expect("Failed to create crates.io client");

    let style = ProgressStyle::with_template(
        "{bar} {pos}/{len} [{elapsed_precise} / {eta_precise}] {per_sec}",
    )
    .unwrap();
    let pb = if hidden {
        ProgressBar::hidden()
    } else {
        ProgressBar::new(metadata.packages.len() as u64)
    }
    .with_style(style);

    let packages = metadata.packages.len();
    let outdated = find_outdated(&client, metadata.packages, prerelease, &pb);
    pb.finish();
    let report = Report::new(packages, outdated);

    if json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        report.print_text();
    }

    if report.outdated.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Versions published a day apart, in this order, none a pre-release
    /// unless its number says so.
    fn versions(nums: &[&str], latest: &str) -> CrateVersions {
        let releases = nums
            .iter()
            .zip(0..)
            .map(|(num, day)| Release {
                version: Version::parse(num).unwrap(),
                published: day * SECONDS_PER_DAY,
            })
            .collect::<Vec<_>>();
        let latest = releases
            .iter()
            .position(|r| r.version.to_string() == latest)
            .unwrap();
        CrateVersions { releases, latest }
    }

    #[test]
    fn newest_matching_is_what_cargo_picks() {
        let v = versions(&["0.1.0", "0.1.1", "0.2.0", "1.0.0"], "1.0.0");
        let req = VersionReq::parse("^0.1").unwrap();
        assert_eq!(
            v.newest_matching(&req).unwrap().version.to_string(),
            "0.1.1"
        );
        let req = VersionReq::parse("^2").unwrap();
        assert!(v.newest_matching(&req).is_none());
    }

    #[test]
    fn releases_since_counts_up_to_the_latest() {
        let v = versions(&["0.1.0", "0.1.1", "0.2.0", "1.0.0", "1.1.0-rc.1"], "1.0.0");
        let current = Version::parse("0.1.1").unwrap();
        // 0.2.0 and 1.0.0: not the pre-release after the latest.
        assert_eq!(v.releases_since(Some(&current)), 2);
        // With nothing published that matches, every release is behind.
        assert_eq!(v.releases_since(None), 4);
    }

    #[test]
    fn releases_since_skips_prereleases_unless_latest_is_one() {
        let v = versions(&["1.0.0", "2.0.0-rc.1", "2.0.0"], "2.0.0");
        let current = Version::parse("1.0.0").unwrap();
        assert_eq!(v.releases_since(Some(&current)), 1);
        let v = versions(&["1.0.0-alpha", "1.0.0-beta"], "1.0.0-beta");
        let current = Version::parse("1.0.0-alpha").unwrap();
        assert_eq!(v.releases_since(Some(&current)), 1);
    }
}
