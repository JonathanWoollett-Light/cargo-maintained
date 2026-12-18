# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.1](https://github.com/JonathanWoollett-Light/cargo-maintained/compare/v0.4.0...v0.4.1) - 2026-12-18

### Fixed

- run as cargo maintained, the subcommand

## [0.4.0](https://github.com/JonathanWoollett-Light/cargo-maintained/compare/v0.3.0...v0.4.0) - 2026-12-18

### Added

- [**breaking**] print the dependency graph by default
- publish the list of shame
- report how far behind each requirement is, add --json and --manifest-path

### Other

- publish from ci.yml's release environment after every check passes
- allow the README's image HTML in markdownlint
- show the output in colour in the README
- add a hero image of the list of shame
- shields
- read crates from the sparse index instead of the crates.io API
- fix typos in the README
- check, release and update dependencies as hearty does
- check the README's usage against --help, skip the axum test by default
- forbid unsafe code and lint with clippy::pedantic
- *(deps)* update Cargo.lock
- *(deps)* bump slab from 0.4.10 to 0.4.11 in the cargo group
- *(deps)* bump crates_io_api from 0.11.0 to 0.12.0
- *(deps)* bump clap from 4.5.41 to 4.5.43

## [0.3.0](https://github.com/JonathanWoollett-Light/cargo-maintained/compare/v0.2.1...v0.3.0) - 2025-07-12

### Added

- [**breaking**] complete rework

### Fixed

- tests and docs

### Other

- reduce test output
- create dependabot.yml
- dependabot
- add CI workflow for Rust projects
- fix clippy
- disable stdout/stderr inheritance in tests
- remove unused documentation link

## [0.2.1](https://github.com/JonathanWoollett-Light/cargo-maintained/compare/v0.2.0...v0.2.1) - 2025-07-10

### Other

- Adds commitlint configuration
- Adds commit message linting workflow
- Updates convco-action to v0.2.0
- Adds conventional commits check workflow
- Adds release-plz workflow
- Update Cargo.toml
- Update main.rs
- Update main.rs
- Update README.md
- Update README.md
- Update README.md
- Update README.md
