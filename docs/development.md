# Developing cargo-maintained

## Testing

`.github/workflows/ci.yml` runs these jobs on every pull request and every push to master. Each runs locally too:

- **CI:** `cargo fmt --check`, `cargo check --all-targets`, `cargo clippy --all-targets -- --deny warnings`, `RUSTDOCFLAGS='--deny warnings' cargo doc --no-deps --document-private-items` and `cargo test`. `src/main.rs` forbids `unsafe` code and turns on `clippy::pedantic`. CI uses the Rust in `rust-toolchain.toml`, which rustup also uses in this folder. Each Rust release can add lints, so a new one arrives as its own Dependabot pull request, where they're fixed.
- **MSRV build:** the binary builds with the `rust-version` in `Cargo.toml`: `cargo +1.88 build --locked`.
- **Dependencies:** `cargo deny check` checks for known vulnerabilities, licences, duplicate or wildcard versions and where crates come from, as set in `deny.toml`, and `cargo machete` for unused dependencies. `audit.yml` also checks for new advisories every week.
- **Workflows:** `actionlint` and `zizmor .` check the workflows and `dependabot.yml`. Actions are pinned to commit SHAs, which Dependabot updates. The exception is actionlint's own Docker image in `ci.yml`, pinned by digest: update it by hand with a newer tag's digest from Docker Hub.
- **Markdown:** `npx markdownlint-cli2`, with the rules and files in `.markdownlint-cli2.yaml`.

The tools install with `cargo install --locked cargo-deny cargo-machete zizmor`, and actionlint from its [releases](https://github.com/rhysd/actionlint/releases). `commitlint.yml` checks each commit message is a [conventional commit](https://www.conventionalcommits.org/), from which release-plz writes the changelog.

`cargo test` runs:

- The unit tests in `src/main.rs`, for how far behind a requirement is counted.
- `tests/integration_tests.rs`, which runs the binary on a new crate (up to date) and on this one (not up to date). These look up every dependency in the crates.io sparse index, so they need the network; they take seconds, and less with the index cache (`src/index.rs`) warm. `axum`, which runs it on a clone of [axum](https://github.com/tokio-rs/axum), takes longer and is `#[ignore]`d: run it with `cargo test -- --ignored`.
- `tests/docs.rs`, whose `readme_usage_is_up_to_date` fails when the README's usage section isn't what `cargo-maintained --help` prints. After changing an option or its help, regenerate it and commit it:

  ```bash
  CARGO_MAINTAINED_BLESS=1 cargo test --test docs
  ```

  A dependency update can change `--help` too, so for Dependabot's pull requests `.github/workflows/dependabot-regenerate.yml` does this and pushes the result.

## The list of shame

`site/index.html` is the GitHub Pages site, which shows `site/data.json`. `scripts/shame.py` writes that: it runs `cargo-maintained --json` on a throwaway crate depending on each of the most downloaded crates. `.github/workflows/pages.yml` runs it every week, and on pushes to master that change the site, the script or the tool, and deploys `site/` (it needs **Settings → Pages → Source: GitHub Actions**, once). To build it locally (100 crates take about two minutes):

```bash
cargo build --release
python3 scripts/shame.py --top 100   # --resume skips crates already in site/data.json
python3 -m http.server -d site       # then open http://localhost:8000
```

The README's hero image (`docs/hero/light.png` and `docs/hero/dark.png`) shows the site's headline figures and the crates furthest behind. It isn't redrawn by the workflow: to bring it up to date with the site, redraw it from the published results (it needs matplotlib) and update the figures in its alt text in the README:

```bash
curl -so site/data.json https://jonathanwoollett-light.github.io/cargo-maintained/data.json
python3 scripts/hero.py
```

## The README's output

The README shows examples of the output, in colour, as SVG images in `docs/output/light` and `docs/output/dark`, since GitHub strips colours from text. `scripts/readme_output.py` draws them from this crate's output. To redraw them after the output changes:

```bash
cargo build --release
python3 scripts/readme_output.py
```

## Releasing

Releases are automatic. On each push to master, the release jobs at the end of `.github/workflows/ci.yml` run once every check has passed, so nothing is published from a commit CI failed. If a file of the published crate has changed since the last release (`exclude` in `Cargo.toml` leaves out `docs/`, `scripts/`, `site/`, `.github/` and `rust-toolchain.toml`) in a commit that isn't `docs`, `ci`, `test` or `style` (`release_commits` in `release-plz.toml`), release-plz opens or updates a release pull request, which bumps the version and adds the new commits to `CHANGELOG.md`, and turns on its auto-merge. When the pull request's checks pass, GitHub merges it, and the workflow publishes the release to crates.io, tags it and creates a GitHub release. To hold a release back, turn off auto-merge on its pull request.

Publishing uses crates.io's trusted publishing, with no token: crates.io accepts only runs of `ci.yml` in the `release` environment, which only the `publish` job uses and the repository's settings let only `master` use. Renaming the workflow or the environment needs the trusted publisher on crates.io changed to match. If a run fails after publishing, release-plz skips the version from then on, as crates.io has it: tag the published commit and create its GitHub release by hand.

cargo-deny's advisories and yanks can fail a commit that passed when it was pushed, as they're published without any change here. So the Dependencies job fails only on errors a change adds (`scripts/deny_diff.py`, against the pull request's base or the commit before the push), and other pull requests keep merging while one is open. Releases wait for it instead: on the release pull request the CI job runs `cargo deny check` in full, and the publish job runs it again before publishing, publishing nothing while it fails. Dependabot's next daily update usually fixes it; then the release pull request passes and merges, or, if it merged already, the next push to master publishes the waiting version.

Dependabot opens pull requests every day for the dependencies, for releases at least a day old, and every week for the actions and the Rust in `rust-toolchain.toml`, for releases at least a week old. `dependabot-auto-merge.yml` turns on their auto-merge, so an update that passes the checks merges, and is then released as above. An update that fails waits for a fix, usually a new Rust whose clippy brings new lints.

GitHub starts no workflows for pushes and merges made with `GITHUB_TOKEN`, so the workflows push and merge these pull requests with a GitHub App's token instead. The repository needs, once:

- A GitHub App owned by the repository's owner, with no webhook and with read and write access to **Contents**, **Pull requests** and **Workflows**, installed on this repository.
- The App's client ID and a private key, as the secrets `BOT_CLIENT_ID` and `BOT_PRIVATE_KEY`, under both **Settings → Secrets and variables → Actions** and **→ Dependabot**. A run that Dependabot starts can only read Dependabot secrets.
- A master ruleset that allows rebase merges and requires the checks of `ci.yml` and `commitlint.yml`.
- An environment `release` (**Settings → Environments**) whose deployment branches are only `master`.
- crates.io trusted publishing for `ci.yml` in this repository, in the environment `release`.
