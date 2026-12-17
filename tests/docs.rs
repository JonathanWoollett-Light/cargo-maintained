//! Checks that the README's usage section is what `cargo-maintained --help`
//! prints. After changing an option or its help, regenerate it with
//!
//! ```text
//! CARGO_MAINTAINED_BLESS=1 cargo test --test docs
//! ```
//!
//! and commit `README.md`. CI does this for Dependabot's pull requests
//! (`.github/workflows/dependabot-regenerate.yml`), since a new clap can lay
//! out `--help` differently.

use std::process::Command;

const BINARY: &str = env!("CARGO_BIN_EXE_cargo-maintained");

/// Set to `1` to write the README's usage rather than check it.
const BLESS_VAR: &str = "CARGO_MAINTAINED_BLESS";

/// The README, whose usage section is `cargo-maintained --help`.
const README_FILE: &str = "README.md";

/// What comes before the README's usage: the rest of its code block is
/// `--help`'s output.
const README_USAGE: &str = "## Usage\n\n```text\n";

/// `cargo-maintained --help`, without colour, as it reads on every platform:
/// the binary called `cargo-maintained`, not `cargo-maintained.exe`.
fn help() -> String {
    let output = Command::new(BINARY)
        .arg("--help")
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n")
        .replace("cargo-maintained.exe", "cargo-maintained")
}

/// The README's usage section is what `cargo-maintained --help` prints. With
/// [`BLESS_VAR`] set to `1`, writes it instead, keeping the README's line
/// endings.
#[test]
fn readme_usage_is_up_to_date() {
    let expected = help();

    let original = std::fs::read_to_string(README_FILE).unwrap();
    let readme = original.replace("\r\n", "\n");
    let start = readme
        .find(README_USAGE)
        .unwrap_or_else(|| panic!("{README_FILE} has no {README_USAGE:?}"))
        + README_USAGE.len();
    let end = start
        + readme[start..]
            .find("```")
            .unwrap_or_else(|| panic!("{README_FILE}'s usage block isn't closed"));
    if readme[start..end] == expected {
        return;
    }
    if std::env::var(BLESS_VAR).is_ok_and(|value| value == "1") {
        let mut blessed = format!("{}{expected}{}", &readme[..start], &readme[end..]);
        if original.contains("\r\n") {
            blessed = blessed.replace('\n', "\r\n");
        }
        std::fs::write(README_FILE, blessed).unwrap();
        return;
    }
    panic!(
        "{README_FILE}'s usage is not `cargo-maintained --help`: regenerate it with \
         `{BLESS_VAR}=1 cargo test --test docs`\n  committed:\n{}\n  generated:\n{expected}",
        &readme[start..end],
    );
}
