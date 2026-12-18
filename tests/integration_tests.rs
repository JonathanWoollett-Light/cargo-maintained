use std::{path::PathBuf, process::Command};

const TEMP_DIR: &str = env!("CARGO_TARGET_TMPDIR");
const BIN: &str = env!("CARGO_BIN_EXE_cargo-maintained");
const MAN_DIR: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn fast_new() {
    const NAME: &str = "new";
    let temp_dir = PathBuf::from(TEMP_DIR);
    let crate_dir = temp_dir.join(NAME);
    if crate_dir.exists() {
        std::fs::remove_dir_all(&crate_dir).unwrap();
    }

    let _cmd = Command::new("cargo")
        .arg("new")
        .arg(NAME)
        .current_dir(&temp_dir)
        .output()
        .unwrap();
    println!("Created project");

    let exe = Command::new(BIN)
        .current_dir(&crate_dir)
        // .stdout(std::process::Stdio::inherit())
        // .stderr(std::process::Stdio::inherit())
        .arg("--hidden")
        .output()
        .unwrap();
    println!("Executed checker");

    assert!(exe.status.success());
}

#[test]
fn fast_this() {
    println!("Started checker");
    let exe = Command::new(BIN)
        .current_dir(MAN_DIR)
        // .stdout(std::process::Stdio::inherit())
        // .stderr(std::process::Stdio::inherit())
        .arg("--hidden")
        .output()
        .unwrap();
    println!("Executed checker");

    assert!(!exe.status.success());
}

/// Run with `cargo test -- --ignored`.
#[test]
#[ignore = "clones axum, which takes a while, and looks up its ~600 dependencies in the crates.io index"]
fn axum() {
    const NAME: &str = "axum";
    let temp_dir = PathBuf::from(TEMP_DIR);
    let crate_dir = temp_dir.join(NAME);
    if !crate_dir.exists() {
        let _cmd = Command::new("git")
            .arg("clone")
            .arg("https://github.com/tokio-rs/axum")
            .current_dir(&temp_dir)
            .output()
            .unwrap();
    }
    println!("Cloned axum project");

    let exe = Command::new(BIN)
        .current_dir(&crate_dir)
        // .stdout(std::process::Stdio::inherit())
        // .stderr(std::process::Stdio::inherit())
        .arg("--hidden")
        .output()
        .unwrap();
    println!("Executed checker");

    assert!(!exe.status.success());
}

/// By default it draws this crate's graph, with its held-back requirements.
#[test]
fn fast_tree() {
    let exe = Command::new(BIN)
        .current_dir(MAN_DIR)
        .args(["--hidden"])
        .output()
        .unwrap();
    assert!(!exe.status.success());
    let stdout = String::from_utf8(exe.stdout).unwrap();
    // Piped, so without colour.
    assert!(!stdout.contains('\x1b'), "{stdout}");
    assert!(stdout.starts_with("cargo-maintained v"), "{stdout}");
    assert!(stdout.contains("├── "), "{stdout}");
    assert!(stdout.contains("(requires "), "{stdout}");
    assert!(
        stdout.contains("requirements hold a dependency back."),
        "{stdout}"
    );
}

/// This crate's graph, with `args`: it has requirements that hold a
/// dependency back, so it fails.
fn graph(args: &[&str]) -> String {
    let exe = Command::new(BIN)
        .current_dir(MAN_DIR)
        .arg("--hidden")
        .args(args)
        .output()
        .unwrap();
    assert!(!exe.status.success(), "{args:?}: {exe:?}");
    String::from_utf8(exe.stdout).unwrap()
}

/// `--split` draws numbered graphs, in order and each once, and links only
/// to graphs it draws, with or without `--top-down` and `--full`.
#[test]
fn fast_tree_split() {
    for args in [
        &["--split"][..],
        &["--split", "--full"],
        &["--split", "--top-down"],
        &["--split", "--top-down", "--full"],
    ] {
        let stdout = graph(args);
        let number = |text: &str| text.split(']').next().unwrap().parse::<usize>().unwrap();
        let headers = stdout
            .lines()
            .filter(|line| line.starts_with('['))
            .map(|line| number(&line[1..]))
            .collect::<Vec<_>>();
        assert!(headers.len() > 1, "{args:?}:\n{stdout}");
        assert_eq!(headers[0], 1, "{args:?}:\n{stdout}");
        assert!(headers.is_sorted_by(|a, b| a < b), "{args:?}:\n{stdout}");
        for link in stdout
            .split("→ [")
            .skip(1)
            .chain(stdout.split("→[").skip(1))
        {
            let link = number(link);
            assert!(
                headers.contains(&link),
                "{args:?}: a link to [{link}], which isn't drawn:\n{stdout}"
            );
        }
        // Every graph but the crate's own leads to a requirement that holds
        // a dependency back, itself or through a graph it links to: the
        // others are elided, even with `--full`.
        for graph in stdout.split("\n\n").filter(|g| g.starts_with('[')).skip(1) {
            assert!(
                graph.contains("(requires ")
                    || graph.contains(" < ")
                    || graph.contains("→ [")
                    || graph.contains("→["),
                "{args:?}: a graph with nothing held back:\n{graph}"
            );
        }
        // Every graph but the crate's own is linked to.
        for line in stdout.lines().filter(|line| line.starts_with('[')).skip(1) {
            assert!(line.contains(" ← ["), "{args:?}: {line}");
        }
    }
}

/// Without `--full`, edges that don't lead to a requirement that holds a
/// dependency back are skipped.
#[test]
fn fast_tree_full() {
    let pruned = graph(&[]);
    let full = graph(&["--full"]);
    assert!(pruned.contains("⋮ ("), "{pruned}");
    assert!(!full.contains('⋮') && !full.contains('…'), "{full}");
    assert!(pruned.lines().count() < full.lines().count());
    // The same requirements hold dependencies back.
    let outdated = |text: &str| text.matches("(requires ").count() > 0;
    assert!(outdated(&pruned) && outdated(&full));
    assert_eq!(pruned.lines().last(), full.lines().last());
}

/// `--top-down` draws the graph as a diagram, with the requirements that
/// hold a dependency back under the dependencies.
#[test]
fn fast_top_down() {
    for args in [&["--top-down"][..], &["--top-down", "--full"]] {
        let stdout = graph(args);
        assert!(
            stdout.trim_start().starts_with("cargo-maintained"),
            "{stdout}"
        );
        assert!(stdout.contains('┴') || stdout.contains('┬'), "{stdout}");
        assert!(stdout.contains(" < "), "{stdout}");
        assert!(
            stdout.contains("requirements hold a dependency back."),
            "{stdout}"
        );
    }
}

/// `--simple` and `--json` don't go together, or with the graph's options.
/// Run as `cargo maintained`, cargo runs `cargo-maintained maintained`,
/// which works as `cargo-maintained` does.
#[test]
fn fast_cargo_subcommand() {
    let run = |args: &[&str]| {
        let exe = Command::new(BIN)
            .current_dir(MAN_DIR)
            .args(args)
            .output()
            .unwrap();
        assert!(
            exe.status.code().is_some_and(|code| code < 2),
            "{args:?}: {exe:?}"
        );
        exe.stdout
    };
    assert_eq!(run(&["maintained", "--simple"]), run(&["--simple"]));
}

#[test]
fn fast_tree_flags() {
    for args in [
        &["--split", "--simple"][..],
        &["--split", "--json"],
        &["--simple", "--json"],
        &["--top-down", "--simple"],
        &["--top-down", "--json"],
        &["--full", "--simple"],
        &["--full", "--json"],
        &["--line-length", "80", "--simple"],
        &["--line-length", "80", "--json"],
    ] {
        let exe = Command::new(BIN)
            .current_dir(MAN_DIR)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(exe.status.code(), Some(2), "{args:?}: {exe:?}");
    }
}

/// `--simple` prints only the offending crates, on one line, without a
/// progress bar.
#[test]
fn fast_simple() {
    let exe = Command::new(BIN)
        .current_dir(MAN_DIR)
        .arg("--simple")
        .output()
        .unwrap();
    assert!(!exe.status.success());
    let stdout = String::from_utf8(exe.stdout).unwrap();
    assert!(
        exe.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&exe.stderr)
    );
    let mut lines = stdout.lines();
    let crates = lines.next().unwrap();
    assert_eq!(lines.next(), None, "{stdout}");
    let names = crates.split(' ').collect::<Vec<_>>();
    assert!(names.len() > 1, "{crates}");
    assert!(names.is_sorted(), "{crates}");
    for name in names {
        assert!(
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)),
            "{crates}"
        );
    }
}

/// `--split` splits graphs until they fit `--line-length`; without it, a
/// graph wider than that gets a warning.
#[test]
fn fast_line_length() {
    for (length, args) in [
        (120, &["--top-down", "--split"][..]),
        (80, &["--top-down", "--split", "--line-length", "80"]),
        (100, &["--split", "--full", "--line-length", "100"]),
    ] {
        let exe = Command::new(BIN)
            .current_dir(MAN_DIR)
            .arg("--hidden")
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8(exe.stdout).unwrap();
        let stderr = String::from_utf8(exe.stderr).unwrap();
        assert!(stderr.is_empty(), "{args:?}: {stderr}");
        // Headers aside: the graphs that link to one can be many.
        for line in stdout.lines().filter(|line| !line.starts_with('[')) {
            assert!(line.chars().count() <= length, "{args:?}: {line}");
        }
    }

    let exe = Command::new(BIN)
        .current_dir(MAN_DIR)
        .args(["--hidden", "--top-down", "--line-length", "60"])
        .output()
        .unwrap();
    let stderr = String::from_utf8(exe.stderr).unwrap();
    assert!(
        stderr.contains("more than the line length of 60: try --split"),
        "{stderr}"
    );
}
