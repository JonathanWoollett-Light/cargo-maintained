#!/usr/bin/env python3
"""Draws the README's hero image from the list of shame's results.

    python scripts/hero.py [DATA_JSON] [--out DIR]

DATA_JSON defaults to site/data.json (written by scripts/shame.py; the
published copy is https://jonathanwoollett-light.github.io/cargo-maintained/data.json).
It writes hero.png in a light and a dark theme, to docs/hero/light.png and
docs/hero/dark.png by default, with the same figures as the site's headline:
the top crates checked, how many have an outdated dependency, and the
versions and years behind in total, then the worst few crates.

Needs matplotlib (`pip install matplotlib`).
"""

from __future__ import annotations

import argparse
import json
import sys
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

try:
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    from matplotlib.patches import FancyBboxPatch
except ImportError:  # pragma: no cover - depends on the environment
    sys.exit("hero.py needs matplotlib: pip install matplotlib")

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_DATA = ROOT / "site" / "data.json"
DEFAULT_OUT = ROOT / "docs" / "hero"

# 16:9, 1920x1080 pixels.
SIZE = (12.8, 7.2)
DPI = 150

# How many of the worst crates get a row.
ROWS = 5

FONTS = ["Fira Sans", "Segoe UI", "Helvetica Neue", "Arial", "DejaVu Sans"]


@dataclass(frozen=True)
class Theme:
    """The colours of one look: the site's, which are crates.io's."""

    background: str
    panel: str
    border: str
    text: str
    muted: str
    track: str
    crates: str
    outdated: str
    versions: str
    years: str


THEMES = {
    "light": Theme(
        background="#F9F7EC",
        panel="#FFFFFF",
        border="#E1DED0",
        text="#383838",
        muted="#6B6B6B",
        track="#EEECE0",
        crates="#3B6837",
        outdated="#C8452C",
        versions="#B07A00",
        years="#2F6FB0",
    ),
    "dark": Theme(
        background="#1D1E1C",
        panel="#282927",
        border="#3A3B38",
        text="#E6E4DA",
        muted="#A5A399",
        track="#353633",
        crates="#9FD196",
        outdated="#FF7B61",
        versions="#FFC832",
        years="#7DB4F0",
    ),
}


def number(value: float) -> str:
    return f"{value:,.0f}"


def years(days: float) -> str:
    return f"{days / 365.25:,.1f} y"


def fitted_text(fig, x, y, text, width, size, minimum, **style):
    """Writes `text` at `size` points, shrunk (down to `minimum`) until it is
    at most `width` wide, in figure coordinates."""
    renderer = fig.canvas.get_renderer()
    artist = fig.text(x, y, text, fontsize=size, **style)
    while size > minimum and artist.get_window_extent(renderer).width > width * fig.bbox.width:
        size -= 0.5
        artist.set_fontsize(size)
    return artist


def panel(fig, theme: Theme, x, y, w, h):
    fig.patches.append(
        FancyBboxPatch(
            (x, y),
            w,
            h,
            boxstyle="round,pad=0,rounding_size=0.012",
            mutation_aspect=SIZE[0] / SIZE[1],
            transform=fig.transFigure,
            facecolor=theme.panel,
            edgecolor=theme.border,
            linewidth=1,
            zorder=-1,
        )
    )


def plot(data: dict, theme: Theme, path: Path) -> None:
    crates = data["crates"]
    shamed = sum(1 for c in crates if c["outdated_crates"] > 0)
    versions = sum(c["versions_behind"] for c in crates)
    days = sum(c["days_behind"] for c in crates)
    # The site's default order: most days behind first.
    worst = sorted(crates, key=lambda c: c["days_behind"], reverse=True)[:ROWS]

    plt.rcParams["font.family"] = FONTS
    fig = plt.figure(figsize=SIZE, dpi=DPI, facecolor=theme.background)

    fitted_text(
        fig,
        0.05,
        0.905,
        f"{shamed} of the top {len(crates)} crates have outdated dependencies",
        0.9,
        30,
        22,
        weight="bold",
        color=theme.text,
        va="center",
    )

    tiles = [
        (number(len(crates)), "top crates checked", theme.crates),
        (number(shamed), "with an outdated dependency", theme.outdated),
        (number(versions), "versions behind, in total", theme.versions),
        (number(round(days / 365.25)), "years behind, in total", theme.years),
    ]
    gap, bottom, height = 0.02, 0.56, 0.26
    width = (0.9 - 3 * gap) / 4
    inner = width - 0.04
    labels = []
    for index, (value, label, colour) in enumerate(tiles):
        x = 0.05 + index * (width + gap)
        panel(fig, theme, x, bottom, width, height)
        fig.patches.append(
            plt.Rectangle((x + 0.02, bottom + height - 0.035), 0.05, 0.01, transform=fig.transFigure, color=colour, zorder=1)
        )
        fitted_text(fig, x + 0.02, bottom + height * 0.5, value, inner, 46, 30, weight="bold", color=colour, va="center")
        labels.append(fitted_text(fig, x + 0.02, bottom + height * 0.17, label, inner, 18, 12, color=theme.muted, va="center"))
    # The labels all at the size the longest fits at.
    smallest = min(label.get_fontsize() for label in labels)
    for label in labels:
        label.set_fontsize(smallest)

    # A row per crate: its days behind as a bar, then its figures.
    ax = fig.add_axes((0.25, 0.08, 0.36, 0.36))
    ax.set_facecolor("none")
    rows = list(range(len(worst)))
    longest = max(c["days_behind"] for c in worst) or 1
    ax.barh(rows, [longest] * len(worst), height=0.6, color=theme.track)
    ax.barh(rows, [c["days_behind"] for c in worst], height=0.6, color=theme.years)
    ax.set_yticks(rows)
    ax.set_yticklabels([c["name"] for c in worst], fontsize=18, weight="bold", color=theme.text)
    ax.invert_yaxis()
    ax.set_xticks([])
    ax.tick_params(length=0)
    ax.set_xlim(0, longest)
    for side in ax.spines.values():
        side.set_visible(False)

    header_y = fig.transFigure.inverted().transform(ax.transAxes.transform((0, 1.02)))[1] + 0.02
    fig.text(0.05, header_y, "Furthest behind", fontsize=15, weight="bold", color=theme.muted, va="center")
    columns = [
        (0.73, "crates", theme.outdated, lambda c: number(c["outdated_crates"])),
        (0.84, "versions", theme.versions, lambda c: number(c["versions_behind"])),
        (0.95, "behind", theme.years, lambda c: years(c["days_behind"])),
    ]
    for x, title, colour, value in columns:
        fig.text(x, header_y, title, fontsize=15, color=theme.muted, ha="right", va="center")
        for row, crate in enumerate(worst):
            y = fig.transFigure.inverted().transform(ax.transData.transform((0, row)))[1]
            fig.text(x, y, value(crate), fontsize=19, weight="bold", color=colour, ha="right", va="center")

    when = datetime.fromisoformat(data["generated"]).strftime("%d %b %Y")
    version = f" v{data['tool_version']}" if data.get("tool_version") else ""
    fig.text(
        0.05,
        0.035,
        f"The {len(crates)} most downloaded crates on crates.io, their whole dependency trees"
        f" · cargo-maintained{version} · {when}",
        fontsize=12,
        color=theme.muted,
        va="center",
    )

    path.parent.mkdir(parents=True, exist_ok=True)
    fig.savefig(path, dpi=DPI, facecolor=theme.background)
    plt.close(fig)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("data", nargs="?", type=Path, default=DEFAULT_DATA)
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args()
    data = json.loads(args.data.read_text(encoding="utf-8"))
    for name, theme in THEMES.items():
        path = args.out / f"{name}.png"
        plot(data, theme, path)
        print(path)


if __name__ == "__main__":
    main()
