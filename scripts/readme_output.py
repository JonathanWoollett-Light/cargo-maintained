#!/usr/bin/env python3
"""Draws the README's examples of cargo-maintained's output as SVG images,
in colour, as a terminal shows them.

GitHub strips the styles from HTML in a README, so coloured text has to be
an image. Build the binary first, then from the repository's root:

    cargo build --release
    python scripts/readme_output.py

It runs cargo-maintained on this crate with colours on, and writes each
example in a light and a dark theme, to docs/output/light/<name>.svg and
docs/output/dark/<name>.svg. Each character is placed at its column, so the
box drawing lines up in whichever monospace font the viewer has.
"""

from __future__ import annotations

import html
import os
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "output"
BINARY = ROOT / "target" / "release" / ("cargo-maintained.exe" if os.name == "nt" else "cargo-maintained")

FONT = "ui-monospace, SFMono-Regular, Menlo, Consolas, 'DejaVu Sans Mono', 'Liberation Mono', monospace"
FONT_SIZE = 14
COLUMN = FONT_SIZE * 0.6
ROW = FONT_SIZE * 1.4
PAD = 16


@dataclass(frozen=True)
class Theme:
    background: str
    border: str
    text: str
    muted: str
    red: str


THEMES = {
    "light": Theme(background="#F6F8FA", border="#D1D9E0", text="#1F2328", muted="#8C959F", red="#CF222E"),
    "dark": Theme(background="#151B23", border="#3D444D", text="#E6EDF3", muted="#6E7681", red="#FF7B72"),
}


@dataclass(frozen=True)
class Example:
    """An excerpt of the output of cargo-maintained with `args`."""

    name: str
    args: tuple[str, ...]
    # Which lines: the graph numbered `graph`, the first `lines` lines, or
    # all of them.
    graph: int | None = None
    lines: int | None = None
    # Whether to end it with a line of `…`.
    more: bool = False


EXAMPLES = [
    Example("tree", (), lines=16, more=True),
    Example("split", ("--split",), lines=7, more=True),
    Example("top-down", ("--top-down", "--split"), graph=2),
    # All of `cargo run --release -- --top-down`.
    Example("top-down-whole", ("--top-down",)),
]

SGR = re.compile(r"\x1b\[([0-9;]*)m")


@dataclass
class Style:
    bold: bool = False
    dim: bool = False
    red: bool = False


def run(args: tuple[str, ...]) -> list[str]:
    env = dict(os.environ, CLICOLOR_FORCE="1")
    env.pop("NO_COLOR", None)
    result = subprocess.run(
        [str(BINARY), "--hidden", *args],
        cwd=ROOT,
        env=env,
        capture_output=True,
        encoding="utf-8",
        check=False,
    )
    if result.returncode not in (0, 1):
        sys.exit(f"cargo-maintained {' '.join(args)} failed:\n{result.stderr}")
    return result.stdout.splitlines()


def excerpt(example: Example, lines: list[str]) -> list[str]:
    if example.graph is not None:
        plain = [SGR.sub("", line) for line in lines]
        start = next(i for i, line in enumerate(plain) if line.startswith(f"[{example.graph}]"))
        end = next((i for i in range(start, len(lines)) if not plain[i]), len(lines))
        lines = lines[start:end]
    elif example.lines is not None:
        lines = lines[: example.lines]
    while lines and not SGR.sub("", lines[-1]).strip():
        lines = lines[:-1]
    if example.more:
        lines = [*lines, "\x1b[2m…\x1b[0m"]
    return lines


def runs(line: str) -> list[tuple[str, Style]]:
    """`line` as runs of text in one style."""
    out = []
    style = Style()
    position = 0
    for match in SGR.finditer(line):
        if match.start() > position:
            out.append((line[position : match.start()], style))
        style = Style(style.bold, style.dim, style.red)
        for code in (match.group(1) or "0").split(";"):
            code = int(code or 0)
            if code == 0:
                style = Style()
            elif code == 1:
                style.bold = True
            elif code == 2:
                style.dim = True
            elif code == 22:
                style.bold = style.dim = False
            elif code in (31, 91):
                style.red = True
            elif code == 39:
                style.red = False
        position = match.end()
    if position < len(line):
        out.append((line[position:], style))
    return out


# The box-drawing characters, as the lines that leave the cell: up, down,
# left, right. They're drawn as lines, which join up between cells, rather
# than as text, which leaves gaps in most fonts.
BOX = {
    "│": (1, 1, 0, 0),
    "─": (0, 0, 1, 1),
    "┌": (0, 1, 0, 1),
    "┐": (0, 1, 1, 0),
    "└": (1, 0, 0, 1),
    "┘": (1, 0, 1, 0),
    "├": (1, 1, 0, 1),
    "┤": (1, 1, 1, 0),
    "┬": (0, 1, 1, 1),
    "┴": (1, 0, 1, 1),
    "┼": (1, 1, 1, 1),
}


def colour(style: Style, theme: Theme) -> str:
    if style.red:
        return theme.red
    if style.dim:
        return theme.muted
    return theme.text


def svg(lines: list[str], theme: Theme) -> str:
    columns = max((len(SGR.sub("", line)) for line in lines), default=0)
    width = round(columns * COLUMN + 2 * PAD)
    height = round(len(lines) * ROW + 2 * PAD)
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">',
        f'<rect x="0.5" y="0.5" width="{width - 1}" height="{height - 1}" rx="6" fill="{theme.background}" stroke="{theme.border}"/>',
    ]
    paths: dict[str, list[str]] = {}
    texts = []
    for row, line in enumerate(lines):
        top = PAD + row * ROW
        middle = top + ROW / 2
        baseline = top + (ROW + FONT_SIZE * 0.7) / 2
        # The line's visible characters, each at its column, in runs of one
        # style; spaces are left out, so no viewer can collapse them.
        spans = []
        column = 0
        for text, style in runs(line):
            fill = colour(style, theme)
            current: list[tuple[int, str]] = []

            def flush() -> None:
                if not current:
                    return
                xs = " ".join(f"{PAD + c * COLUMN:.1f}" for c, _ in current)
                attributes = [f'x="{xs}"']
                if fill != theme.text:
                    attributes.append(f'fill="{fill}"')
                if style.bold:
                    attributes.append('font-weight="bold"')
                chars = html.escape("".join(ch for _, ch in current))
                spans.append(f"<tspan {' '.join(attributes)}>{chars}</tspan>")
                current.clear()

            for ch in text:
                if ch in BOX:
                    flush()
                    up, down, left, right = BOX[ch]
                    centre = PAD + column * COLUMN + COLUMN / 2
                    segments = paths.setdefault(fill, [])
                    if up:
                        segments.append(f"M{centre:.1f} {top:.1f}V{middle:.1f}")
                    if down:
                        segments.append(f"M{centre:.1f} {middle:.1f}V{top + ROW:.1f}")
                    if left:
                        segments.append(f"M{centre - COLUMN / 2:.1f} {middle:.1f}H{centre:.1f}")
                    if right:
                        segments.append(f"M{centre:.1f} {middle:.1f}H{centre + COLUMN / 2:.1f}")
                elif ch == " ":
                    flush()
                else:
                    current.append((column, ch))
                column += 1
            flush()
        if spans:
            texts.append(f'<text y="{baseline:.1f}">{"".join(spans)}</text>')
    for fill, segments in paths.items():
        out.append(
            f'<path d="{"".join(segments)}" stroke="{fill}" stroke-width="1.2" fill="none" stroke-linecap="square"/>'
        )
    out.append(f'<g font-family="{html.escape(FONT)}" font-size="{FONT_SIZE}" fill="{theme.text}">')
    out.extend(texts)
    out.append("</g>")
    out.append("</svg>")
    return "\n".join(out) + "\n"


def main() -> None:
    if not BINARY.exists():
        sys.exit(f"{BINARY} doesn't exist: run `cargo build --release` first")
    for example in EXAMPLES:
        lines = excerpt(example, run(example.args))
        for name, theme in THEMES.items():
            path = OUT / name / f"{example.name}.svg"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(svg(lines, theme), encoding="utf-8", newline="\n")
            print(path.relative_to(ROOT))


if __name__ == "__main__":
    main()
