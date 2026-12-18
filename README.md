# cargo-maintained

[![Crates.io](https://img.shields.io/crates/v/cargo-maintained)](https://crates.io/crates/cargo-maintained)
[![Deps.rs Crate Dependencies (latest)](https://img.shields.io/deps-rs/cargo-maintained/latest)](https://crates.io/crates/cargo-maintained/dependencies)
[![Crates.io Size](https://img.shields.io/crates/size/cargo-maintained)](https://crates.io/crates/cargo-maintained)
[![Website](https://img.shields.io/website?url=https%3A%2F%2Fjonathanwoollett-light.github.io%2Fcargo-maintained%2F)](https://jonathanwoollett-light.github.io/cargo-maintained/)

<a href="https://jonathanwoollett-light.github.io/cargo-maintained/"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/JonathanWoollett-Light/cargo-maintained/HEAD/docs/hero/dark.png"><img alt="50 of the top 100 crates on crates.io have outdated dependencies: 1,620 versions and 396 years behind in total" src="https://raw.githubusercontent.com/JonathanWoollett-Light/cargo-maintained/HEAD/docs/hero/light.png"></picture></a>

A tool to check crates are up to date.

More specifically, it checks that all crates in the dependency tree use the latest versions of all their dependencies.

## How is this different to [cargo-outdated](https://crates.io/crates/cargo-outdated)?

`cargo-outdated` tells you when to run `cargo-update` to update `Cargo.lock`.

This tool tells you when to update `Cargo.toml`.

`cargo-outdated` tells you when version requirements support using a newer version of a crate. *`cargo update --check` if that existed.*

This tool tells you when version requirements are preventing using the latest versions of crates. *So you can post an issue on their repository to update their crate before it starts breaking your compilation process, and maybe a follow-up so they start using dependabot, and maybe a followup so they automate releases.*

## Why would I use this?

Because a large number of Rust crates only patch their latest release so if you (or any of your dependencies) stop using their latest release you are insecure.

Because a large number of Rust crates release breaking changes capable of breaking your compilation if the whole eco-system doesn't update (see issues with crate compilation breaking as a result of `rand` `2.*.*`).

## Installation

```text
cargo install cargo-maintained
```

## Usage

```text
Usage: cargo-maintained [OPTIONS]

Options:
      --prerelease             Whether to include pre-release versions in the check
      --hidden                 Whether to hide the progress bar
      --json                   Print the report as JSON, rather than the dependency graph
      --simple                 Print only the crates with a requirement that holds a dependency back, separated by spaces, rather than the dependency graph, and no progress bar
      --split                  Print the dependency graph as a graph per direct dependency, linking to each other where they share dependencies, rather than one graph per crate, and split those until they fit --line-length
      --top-down               Draw the dependency graph top down, as a tree diagram, with each package drawn once and links to it elsewhere
      --full                   Draw every dependency in the dependency graph, not only the ones on the way to a requirement that holds a dependency back
      --line-length <COLUMNS>  The widest the dependency graph should be: --split splits it until each graph fits [default: 120]
      --manifest-path <PATH>   Path to the Cargo.toml of the crate or workspace to check
  -h, --help                   Print help
```

By default it prints the dependency graph, like `cargo tree`. Each node is a package at the version Cargo resolved, so a crate resolved at two versions appears twice. Each edge is a requirement, and it's red when it doesn't allow the dependency's latest version. Here the red edges come from the tree Cargo resolved, while `--simple` and `--json` check the requirements of each crate's latest version. A package whose dependencies were already drawn is marked `(*)`.

Only the edges that hold a dependency back, or lead to one that does, are drawn. `⋮ (n more)` stands for the dependencies skipped between them, and `…` after a package for all of its dependencies. `--full` draws every edge. With `--split`, though, a dependency that doesn't lead to one held back still ends in `…`, so the graphs stay to the point.

```text
cargo-maintained v0.3.1
├── ⋮ (2 more)
├── cargo_metadata v0.21.0 (requires ^0.21.0, latest 0.23.1)
│   ├── ⋮ (1 more)
│   ├── cargo-platform v0.2.0 (requires ^0.2.0, latest 0.3.3) …
│   ├── cargo-util-schemas v0.8.2 (requires ^0.8.1, latest 0.15.0)
│   │   ├── ⋮ (3 more)
│   │   ├── serde-value v0.7.0
│   │   │   ├── ordered-float v2.10.1 (requires ^2.0.0, latest 5.5.1) …
│   │   │   └── ⋮ (1 more)
│   │   ├── ⋮ (1 more)
│   │   ├── toml v0.8.23 (requires ^0.8.20, latest 1.2.3+spec-1.1.0)
│   │   │   ├── ⋮ (1 more)
│   │   │   ├── serde_spanned v0.6.9 (requires ^0.6.9, latest 1.1.3) …
│   │   │   ├── toml_datetime v0.6.11 (requires ^0.6.11, latest 1.1.3+spec-1.1.0) …
│   │   │   └── toml_edit v0.22.27 (requires ^0.22.27, latest 0.25.22+spec-1.1.0)
…
```

Large graphs are easier to read with `--split`, which splits them until each fits in `--line-length` columns, 120 by default. The crate's graph then shows only its direct dependencies, and each of them gets a numbered graph of its own. A package that more than one of those graphs reaches gets a graph too. Each package's dependencies are drawn in one graph only, and the other graphs link to it (`→ [n]`). Each graph lists the graphs that link to it (`← [n]`). A graph with nothing to draw isn't printed.

```text
[1] cargo-maintained v0.3.1
├── ⋮ (2 more)
├── cargo_metadata v0.21.0 (requires ^0.21.0, latest 0.23.1) → [2]
├── ⋮ (2 more)
├── reqwest v0.13.5 → [3]
└── ⋮ (3 more)
…
```

`--top-down` draws each graph as a tree diagram instead, its root at the top. Each package is drawn in full once, where it's closest to the root, and labelled, e.g. `(a)`. Everywhere else it's a link to that label, `→(a)`, or with `--split`, to another graph, `→[n]`. A red edge has the requirement and the latest version under the dependency. Three or more dependencies that have none of their own drawn are stacked in one column. Here `…` stands for skipped dependencies between drawn ones, and `⋮` under a package for all of its dependencies. A graph wider than `--line-length` gets a warning on stderr. With `--split`, graphs are split until they fit.

```text
[2] ← [1]
        cargo_metadata
            v0.21.0
┌──────────────┴──────────────┐
│                             │
├ ⋮                  cargo-util-schemas
├ cargo-platform v0.2.0 …  v0.8.2
│ ^0.2.0 < 0.3.3       ^0.8.1 < 0.15.0
└ ⋮          ┌─────────┬──────┴─────────────────┐
             │         │                        │
             └ ⋮  serde-value                 toml
                    v0.7.0                   v0.8.23
                   ┌───┴────┐            ^0.8.20 < 1.2.3
                   │        │  ┌────────────────┴────────────────┐
             ordered-float  …  │                                 │
                v2.10.1        ├ ⋮                           toml_edit
            ^2.0.0 < 5.5.1     ├ serde_spanned v0.6.9 (a) …  v0.22.27
                   ⋮           │ ^0.6.9 < 1.1.3         ^0.22.27 < 0.25.22
                               └ toml_datetime v0.6.11 (b) …     │
                                 ^0.6.11 < 1.1.3                 │
                                                                 ├ ⋮
                                                                 ├ serde_spanned →(a)
                                                                 │ ^0.6.9 < 1.1.3
                                                                 ├ toml_datetime →(b)
                                                                 │ ^0.6.11 < 1.1.3
                                                                 ├ ⋮
                                                                 └ winnow v0.7.15 …
                                                                   ^0.7.10 < 1.0.5
```

`--simple` prints only the crates with a requirement that holds a dependency back, separated by spaces on one line, and nothing else: no progress bar, so it seems to hang until it's done, and nothing at all when every dependency is up to date. It's made for scripts, e.g. `for crate in $(cargo-maintained --simple); do …; done`. `--json` prints the whole report as JSON: for each requirement that holds a dependency back, the version it allows, how many releases that is behind the latest and how many days older it is, and their totals.

## The list of shame

[The list of shame](https://jonathanwoollett-light.github.io/cargo-maintained/) ranks the most downloaded crates on crates.io by how far their dependency trees are behind, as `cargo-maintained` reports them. It's rebuilt every week by `.github/workflows/pages.yml`, which runs [`scripts/shame.py`](scripts/shame.py).

## Examples

`cargo-maintained --simple` on this crate prints:

```text
anstyle anstyle-parse atomic-waker base64 bumpalo camino cargo-util-schemas clap console displaydoc encode_unicode errno futures-util h2 hashbrown httparse hyper-util icu_collections icu_locale_core icu_normalizer icu_provider indexmap indicatif ipnet litemap mio once_cell openssl openssl-sys ordered-float portable-atomic potential_utf reqwest ring rustix rustls rustls-pki-types serde-untagged serde-value smallvec socket2 subtle syn tempfile tinystr tokio tokio-native-tls tokio-util toml toml_edit toml_write tower tower-http tower-service tracing unicode-ident unicode-xid want wasi web-time windows-targets winnow writeable yoke zeroize zerotrie zerovec zerovec-derive
```

It reads crates from the [crates.io sparse index](https://doc.rust-lang.org/cargo/reference/registry-index.html#sparse-protocol), the files Cargo itself resolves dependencies from, many at a time. They're cached in `cargo-maintained/index` in your user cache folder (`$XDG_CACHE_HOME` or `~/.cache` on Linux, `~/Library/Caches` on macOS, `%LOCALAPPDATA%` on Windows) and checked for changes after 10 minutes, so a second run takes well under a second. Delete that folder to clear the cache.

`cargo-maintained --simple` on [axum](https://github.com/tokio-rs/axum) prints:

```text
aead aes aes-gcm ahash aho-corasick android-tzdata arc-swap askama askama_derive askama_escape askama_parser assert-json-diff async-session atoi atomic-waker aws-lc-rs aws-lc-sys axum-server backtrace base64 bincode bindgen bitvec blake3 block-buffer bson bumpalo byteorder cexpr chrono clang-sys combine concurrent-queue constant_time_eq convert_case cookie crc32fast crossbeam-epoch crossbeam-queue crossbeam-utils crypto-common crypto-mac ctr deadpool der digest displaydoc dotenvy dsl_auto_type encoding_rs etcetera event-listener eventsource-stream fastrand flume futures-intrusive futures-timer futures-util generic-array ghash glob h2 hashbrown hdrhistogram hex hickory-proto hickory-resolver hkdf hmac home hostname http http-range-header httparse httpdate hyper-util iana-time-zone icu_collections icu_locid icu_locid_transform icu_normalizer icu_provider inout ipconfig ipnet itertools jobserver jsonwebtoken lazy_static libloading listenfd litemap matchit md-5 metrics metrics-util mime_guess mio mongodb mongodb-internal-macros multer native-tls nom nu-ansi-term num-bigint num-bigint-dig oauth2 object openssl openssl-sys parking_lot parking_lot_core pbkdf2 pem pkcs1 pkcs8 polyval portable-atomic postgres-protocol postgres-types quanta quickcheck quinn quinn-proto quinn-udp rand raw-cpuid redis regex regex-automata reqwest reqwest-eventsource ring rsa rustc-hash rustc_version rustix rustls-pki-types schannel security-framework serde_with_macros sha-1 sha1 sha1_smol sha2 sharded-slab signature simple_asn1 sketches-ddsketch socket2 spin spki sqlformat sqlx sqlx-core sqlx-mysql sqlx-postgres sqlx-sqlite subtle system-configuration tempfile thread_local time tinystr tinyvec tokio tokio-native-tls tokio-postgres tokio-rustls tokio-tungstenite tower tower-http tower-service tracing tracing-log tracing-subscriber tungstenite typed-json typenum unicode-bidi unicode-ident uuid validator_derive valuable want wasi web-time webpki-roots which widestring winapi-util winnow winreg writeable yoke zerocopy zerocopy-derive zerovec zerovec-derive zstd-sys
```

## Development

Testing, CI and releasing are covered in [docs/development.md](docs/development.md).
