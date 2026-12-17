#!/usr/bin/env python3
"""Runs cargo-maintained on the most downloaded crates on crates.io and writes
site/data.json, which site/index.html (the list of shame) shows.

For each crate it makes a throwaway crate that depends on the crate's latest
version and runs `cargo-maintained --json` on it, so the crate's whole
dependency tree is checked, as `cargo-maintained` would check it for anyone
depending on it.

    cargo build --release
    python3 scripts/shame.py --top 100

The results are written after each crate, so a partial run still shows. With
--resume, crates already in the output (for the same version) are skipped.
"""

import argparse
import json
import subprocess
import sys
import tempfile
import time
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
USER_AGENT = "cargo-maintained (github.com/JonathanWoollett-Light/cargo-maintained)"
API = "https://crates.io/api/v1"
# cargo-maintained exits 0 when everything is up to date and 1 when something
# isn't: both mean it ran.
RAN = (0, 1)
# A per-crate limit, far above the seconds the largest trees take.
TIMEOUT_SECONDS = 30 * 60
# A crate that fails (usually crates.io refusing requests for a while) is
# tried again after these pauses.
RETRY_PAUSES_SECONDS = (60, 300)


def get_json(url):
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.load(response)


def top_crates(count):
    """The `count` most downloaded crates, most first."""
    crates = []
    page = 1
    while len(crates) < count:
        per_page = min(100, count - len(crates))
        data = get_json(f"{API}/crates?sort=downloads&per_page={per_page}&page={page}")
        if not data["crates"]:
            break
        crates.extend(data["crates"])
        page += 1
        time.sleep(1)  # crates.io's crawler policy: at most a request a second.
    return crates[:count]


def check(binary, name, version):
    """cargo-maintained's JSON report on a crate depending on `name` `version`."""
    with tempfile.TemporaryDirectory(prefix="shame-") as directory:
        directory = Path(directory)
        (directory / "src").mkdir()
        (directory / "src" / "lib.rs").write_text("", encoding="utf-8")
        (directory / "Cargo.toml").write_text(
            "[package]\n"
            'name = "shame-probe"\n'
            'version = "0.0.0"\n'
            'edition = "2021"\n'
            "publish = false\n"
            "[dependencies]\n"
            f'{json.dumps(name)} = "={version}"\n'
            # Its own workspace, should the temporary folder be inside another.
            "[workspace]\n",
            encoding="utf-8",
        )
        result = subprocess.run(
            [str(binary), "--json", "--hidden", "--manifest-path", str(directory / "Cargo.toml")],
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=TIMEOUT_SECONDS,
        )
    if result.returncode not in RAN:
        # The panic's message, not Rust's note about backtraces.
        lines = [line for line in result.stderr.splitlines() if line.strip() and not line.startswith("note:")]
        raise RuntimeError(lines[-1] if lines else f"exit {result.returncode}")
    return json.loads(result.stdout)


def summarise(rank, crate, version, report):
    outdated = report["outdated"]
    return {
        "rank": rank,
        "name": crate["name"],
        "version": version,
        "downloads": crate["downloads"],
        "description": (crate.get("description") or "").strip(),
        "packages": report["packages"],
        "outdated_crates": report["outdated_crates"],
        "outdated_requirements": len(outdated),
        "offending_crates": len(report["offending_crates"]),
        "versions_behind": report["versions_behind"],
        "days_behind": report["days_behind"],
        # Requirements the crate itself has, rather than its dependencies.
        "direct": sum(1 for o in outdated if o["dependent"] == crate["name"]),
        "outdated": sorted(outdated, key=lambda o: (-o["days_behind"], -o["versions_behind"])),
    }


def tool_version():
    manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    for line in manifest.splitlines():
        if line.startswith("version"):
            return line.split('"')[1]
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--top", type=int, default=100, help="how many crates (default 100)")
    parser.add_argument("--out", type=Path, default=ROOT / "site" / "data.json")
    parser.add_argument(
        "--binary",
        type=Path,
        default=ROOT / "target" / "release" / ("cargo-maintained.exe" if sys.platform == "win32" else "cargo-maintained"),
    )
    parser.add_argument("--resume", action="store_true", help="keep results already in --out")
    args = parser.parse_args()

    if not args.binary.exists():
        sys.exit(f"{args.binary} doesn't exist: run `cargo build --release` first")

    previous = {}
    if args.resume and args.out.exists():
        old = json.loads(args.out.read_text(encoding="utf-8"))
        previous = {c["name"]: c for c in old["crates"]}

    data = {
        "generated": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "tool_version": tool_version(),
        "top": args.top,
        "crates": [],
        "errors": [],
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)

    crates = top_crates(args.top)
    for rank, crate in enumerate(crates, start=1):
        name = crate["name"]
        version = crate.get("max_stable_version") or crate["max_version"]
        old = previous.get(name)
        if old and old["version"] == version:
            data["crates"].append({**old, "rank": rank, "downloads": crate["downloads"]})
            continue
        print(f"[{rank}/{len(crates)}] {name} {version}", file=sys.stderr, flush=True)
        started = time.monotonic()
        report = None
        for pause in (*RETRY_PAUSES_SECONDS, None):
            try:
                report = check(args.binary, name, version)
                break
            except Exception as error:  # noqa: BLE001: recorded, and the run goes on.
                print(f"  failed: {error}", file=sys.stderr)
                if pause is None:
                    data["errors"].append({"rank": rank, "name": name, "version": version, "error": str(error)})
                else:
                    print(f"  retrying in {pause}s", file=sys.stderr)
                    time.sleep(pause)
        if report is not None:
            summary = summarise(rank, crate, version, report)
            data["crates"].append(summary)
            print(
                f"  {summary['outdated_crates']} outdated crates, {summary['versions_behind']} versions, "
                f"{summary['days_behind']} days behind ({time.monotonic() - started:.0f}s)",
                file=sys.stderr,
            )
        args.out.write_text(json.dumps(data, indent=1) + "\n", encoding="utf-8")

    args.out.write_text(json.dumps(data, indent=1) + "\n", encoding="utf-8")
    print(f"Wrote {args.out}: {len(data['crates'])} crates, {len(data['errors'])} errors", file=sys.stderr)


if __name__ == "__main__":
    main()
