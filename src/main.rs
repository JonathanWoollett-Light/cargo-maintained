#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

mod index;
mod tree;

use cargo_metadata::{CargoOpt, MetadataCommand};
use clap::Parser;
use index::{Index, IndexDependency, IndexVersion};
use indicatif::{ProgressBar, ProgressStyle};
use semver::{Version, VersionReq};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::process::ExitCode;

/// Seconds in a day, to turn the gap between two publish times into days.
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;

#[derive(Parser, Debug)]
#[allow(clippy::struct_excessive_bools)]
struct Args {
    /// Whether to include pre-release versions in the check.
    #[arg(long, default_value = "false")]
    prerelease: bool,
    /// Whether to hide the progress bar.
    #[arg(long, default_value = "false")]
    hidden: bool,
    /// Print the report as JSON, rather than the dependency graph.
    #[arg(long, default_value = "false", conflicts_with = "simple")]
    json: bool,
    /// Print only the crates with a requirement that holds a dependency
    /// back, separated by spaces, rather than the dependency graph, and no
    /// progress bar.
    #[arg(long, default_value = "false")]
    simple: bool,
    /// Print the dependency graph as a graph per direct dependency, linking
    /// to each other where they share dependencies, rather than one graph
    /// per crate, and split those until they fit --line-length.
    #[arg(long, default_value = "false", conflicts_with_all = ["json", "simple"])]
    split: bool,
    /// Draw the dependency graph top down, as a tree diagram, with each
    /// package drawn once and links to it elsewhere.
    #[arg(long, default_value = "false", conflicts_with_all = ["json", "simple"])]
    top_down: bool,
    /// Draw every dependency in the dependency graph, not only the ones on
    /// the way to a requirement that holds a dependency back.
    #[arg(long, default_value = "false", conflicts_with_all = ["json", "simple"])]
    full: bool,
    /// The widest the dependency graph should be: --split splits it until
    /// each graph fits.
    #[arg(long, value_name = "COLUMNS", default_value_t = 120, conflicts_with_all = ["json", "simple"])]
    line_length: usize,
    /// Path to the Cargo.toml of the crate or workspace to check.
    #[arg(long, value_name = "PATH")]
    manifest_path: Option<PathBuf>,
}

/// A published, unyanked version of a crate.
struct Release {
    version: Version,
    /// When it was published, in seconds since the Unix epoch, if the index
    /// says.
    published: Option<i64>,
}

/// What the index says about a crate's versions.
struct CrateVersions {
    /// Unyanked versions, oldest first.
    releases: Vec<Release>,
    /// The index into `releases` of the latest version.
    latest: usize,
    /// The latest version's requirements.
    latest_deps: Vec<IndexDependency>,
}

impl CrateVersions {
    /// A crate's unyanked versions, or `None` if it has none we can use: no
    /// release, and no pre-release either or `prerelease` is off.
    fn from_index(versions: Vec<IndexVersion>, prerelease: bool) -> Option<Self> {
        // Skip yanked versions and versions we can't parse.
        let mut releases = versions
            .into_iter()
            .filter(|v| !v.yanked)
            .filter_map(|v| {
                let release = Release {
                    version: Version::parse(&v.vers).ok()?,
                    published: v.pubtime.as_deref().and_then(index::parse_pubtime),
                };
                Some((release, v.deps))
            })
            .collect::<Vec<_>>();
        releases.sort_by(|(a, _), (b, _)| a.version.cmp(&b.version));

        // The latest version that isn't a pre-release. If there isn't one, the
        // latest pre-release, if `prerelease` is on.
        let latest = releases
            .iter()
            .rposition(|(r, _)| r.version.pre.is_empty())
            .or_else(|| (prerelease && !releases.is_empty()).then(|| releases.len() - 1))?;
        let latest_deps = std::mem::take(&mut releases[latest].1);
        let releases = releases.into_iter().map(|(r, _)| r).collect();
        Some(Self {
            releases,
            latest,
            latest_deps,
        })
    }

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
    /// Days between publishing `current` and the latest: 0 if the index
    /// doesn't say when either was published.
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

/// Fetches `names` from the index, as [`CrateVersions`].
fn fetch(
    index: &Index,
    names: &[String],
    prerelease: bool,
    pb: &ProgressBar,
) -> HashMap<String, Option<CrateVersions>> {
    pb.inc_length(names.len() as u64);
    index
        .get_many(names, || pb.inc(1))
        .into_iter()
        .map(|(name, versions)| {
            let versions = versions.and_then(|v| CrateVersions::from_index(v, prerelease));
            (name, versions)
        })
        .collect()
}

/// The requirements of the latest version of each crates.io package in
/// `packages` that don't allow their dependency's latest version, and what
/// the index says about each crate it looked up.
fn find_outdated(
    index: &Index,
    packages: &[cargo_metadata::Package],
    prerelease: bool,
    pb: &ProgressBar,
) -> (Vec<Outdated>, HashMap<String, Option<CrateVersions>>) {
    let names = packages
        .iter()
        .filter(|p| {
            p.source
                .as_ref()
                .is_some_and(cargo_metadata::Source::is_crates_io)
        })
        .map(|p| p.name.to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();

    // The packages, then the crates their latest versions require that
    // aren't among them.
    let mut crates = fetch(index, &names, prerelease, pb);
    let dependencies = crates
        .values()
        .flatten()
        .flat_map(|c| &c.latest_deps)
        .filter(|d| d.registry.is_none())
        .map(|d| d.crate_name().to_owned())
        .filter(|name| !crates.contains_key(name))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    crates.extend(fetch(index, &dependencies, prerelease, pb));

    // (Dependent, dependency, requirement) -> what it's missing. A crate can
    // list a dependency more than once (e.g. as a normal and a dev
    // dependency), which counts once.
    let mut outdated: BTreeMap<(String, String, String), Outdated> = BTreeMap::new();
    for name in &names {
        let Some(Some(package)) = crates.get(name) else {
            continue;
        };
        for dep in package.latest_deps.iter().filter(|d| d.registry.is_none()) {
            let Ok(req) = VersionReq::parse(&dep.req) else {
                continue;
            };
            let dependency_name = dep.crate_name();
            let key = (name.clone(), dependency_name.to_owned(), dep.req.clone());
            if outdated.contains_key(&key) {
                continue;
            }
            let Some(Some(dependency)) = crates.get(dependency_name) else {
                continue;
            };
            let latest = dependency.latest();
            if req.matches(&latest.version) {
                continue;
            }
            let current = dependency.newest_matching(&req);
            let days_behind = current
                .and_then(|c| Some((latest.published? - c.published?) / SECONDS_PER_DAY))
                .unwrap_or(0)
                .max(0);
            outdated.insert(
                key,
                Outdated {
                    dependent: name.clone(),
                    dependency: dependency_name.to_owned(),
                    requirement: dep.req.clone(),
                    current: current.map(|c| c.version.to_string()),
                    latest: latest.version.to_string(),
                    versions_behind: dependency.releases_since(current.map(|c| &c.version)),
                    days_behind,
                },
            );
        }
    }
    (outdated.into_values().collect(), crates)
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

    /// The crates with a requirement that holds a dependency back,
    /// separated by spaces, and nothing else: nothing at all when there are
    /// none.
    fn print_simple(&self) {
        if !self.offending_crates.is_empty() {
            let offending = self.offending_crates.iter().map(String::as_str);
            println!("{}", offending.collect::<Vec<_>>().join(" "));
        }
    }
}

/// The arguments without the `maintained` that cargo adds when run as
/// `cargo maintained`, which runs `cargo-maintained maintained ...`. Run as
/// `cargo-maintained`, they're as given: this takes no positional arguments,
/// so a first argument of `maintained` can only be cargo's.
fn args(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> impl Iterator<Item = std::ffi::OsString> {
    let mut args = args.into_iter().peekable();
    let binary = args.next();
    if args.peek().is_some_and(|arg| arg == "maintained") {
        args.next();
    }
    binary.into_iter().chain(args)
}

// TODO Add ability to specify strictness (e.g. latest major, or latest major-minor or latest major-minor-patch etc.)
fn main() -> ExitCode {
    let Args {
        prerelease,
        hidden,
        json,
        simple,
        split,
        top_down,
        full,
        line_length,
        manifest_path,
    } = Args::parse_from(args(std::env::args_os()));

    // Get metadata for current crate/workspace
    let mut command = MetadataCommand::new();
    command.features(CargoOpt::AllFeatures);
    if let Some(manifest_path) = manifest_path {
        command.manifest_path(manifest_path);
    } else {
        command.current_dir(std::env::current_dir().unwrap());
    }
    let metadata = command.exec().expect("Failed to read cargo metadata");

    let index = Index::new(index::default_cache_dir());

    let style = ProgressStyle::with_template(
        "{bar} {pos}/{len} [{elapsed_precise} / {eta_precise}] {per_sec}",
    )
    .unwrap();
    let pb = if hidden || simple {
        ProgressBar::hidden()
    } else {
        ProgressBar::new(0)
    }
    .with_style(style);

    let packages = metadata.packages.len();
    let (outdated, crates) = find_outdated(&index, &metadata.packages, prerelease, &pb);
    pb.finish();
    let report = Report::new(packages, outdated);

    if json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else if simple {
        report.print_simple();
    } else {
        tree::Graph::new(&metadata, &crates, full, split).print(top_down, line_length);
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

    /// The arguments [`args`] gives for these.
    fn parsed(given: &[&str]) -> Vec<String> {
        args(given.iter().map(std::ffi::OsString::from))
            .map(|arg| arg.into_string().unwrap())
            .collect()
    }

    #[test]
    fn drops_the_subcommand_cargo_adds() {
        let bin = "cargo-maintained";
        assert_eq!(parsed(&[bin, "maintained", "--simple"]), [bin, "--simple"]);
        assert_eq!(parsed(&[bin, "maintained"]), [bin]);
        assert_eq!(parsed(&[bin, "--simple"]), [bin, "--simple"]);
        assert_eq!(parsed(&[bin]), [bin]);
        // Only the first: a second is an argument, for clap to refuse.
        assert_eq!(
            parsed(&[bin, "maintained", "maintained"]),
            [bin, "maintained"]
        );
    }

    /// Versions published a day apart, in this order, none a pre-release
    /// unless its number says so.
    fn versions(nums: &[&str], latest: &str) -> CrateVersions {
        let releases = nums
            .iter()
            .zip(0..)
            .map(|(num, day)| Release {
                version: Version::parse(num).unwrap(),
                published: Some(day * SECONDS_PER_DAY),
            })
            .collect::<Vec<_>>();
        let latest = releases
            .iter()
            .position(|r| r.version.to_string() == latest)
            .unwrap();
        CrateVersions {
            releases,
            latest,
            latest_deps: Vec::new(),
        }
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
