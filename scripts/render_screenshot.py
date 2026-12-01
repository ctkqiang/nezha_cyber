#!/usr/bin/env python3
"""把 `screen_preview` 的离屏渲染结果画成 README 用的演示图。

用法：
    python3 scripts/render_screenshot.py [输出路径，默认 docs/demo.png]

依赖：
    cargo、rsvg-convert（brew install librsvg）、Python 3.9+
"""

import html
import json
import shutil
import subprocess
import sys
import tempfile
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "docs" / "demo.png"

FONT_SIZE = 28.0
CELL_W = FONT_SIZE * 0.6
LINE_H = FONT_SIZE * 1.34
PAD = 28.0
TITLE_H = 56.0
BG = "#0f1012"
CARD = "#161719"
BORDER = "#2a2c30"
TITLE_FG = "#8b8f98"


def cell_width(ch: str) -> int:
    if not ch:
        return 1
    if unicodedata.combining(ch):
        return 0
    return 2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1


def run_preview(*extra_args: str) -> dict:
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--example", "screen_preview", "--", "--json", *extra_args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(result.stdout)


def build_svg(screen: dict, subtitle: str) -> str:
    width = PAD * 2 + screen["width"] * CELL_W
    height = TITLE_H + PAD * 2 + screen["height"] * LINE_H
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0f}" height="{height:.0f}" '
        f'viewBox="0 0 {width:.0f} {height:.0f}">',
        "<defs>",
        '<filter id="shadow" x="-20%" y="-20%" width="140%" height="140%">',
        '<feDropShadow dx="0" dy="6" stdDeviation="18" flood-color="#000" flood-opacity="0.45"/>',
        "</filter>",
        "</defs>",
        f'<rect width="100%" height="100%" fill="{BG}"/>',
        f'<rect x="0" y="0" width="{width:.0f}" height="{height:.0f}" fill="{CARD}" filter="url(#shadow)"/>',
        f'<line x1="0" y1="{TITLE_H:.0f}" x2="{width:.0f}" y2="{TITLE_H:.0f}" stroke="{BORDER}"/>',
        # 窗口按钮
        '<circle cx="28" cy="28" r="7" fill="#ff5f57"/>',
        '<circle cx="52" cy="28" r="7" fill="#febc2e"/>',
        '<circle cx="76" cy="28" r="7" fill="#28c840"/>',
        f'<text x="{width/2:.0f}" y="34" text-anchor="middle" font-family="SFMono-Regular, Menlo, monospace" '
        f'font-size="15" fill="{TITLE_FG}">{html.escape(subtitle)}</text>',
    ]

    font = "SFMono-Regular, Menlo, PingFang SC, Hiragino Sans GB, Arial Unicode MS, monospace"
    for row_index, spans in enumerate(screen["rows"]):
        x = PAD
        y = TITLE_H + PAD + (row_index + 1) * LINE_H - FONT_SIZE * 0.32
        for span in spans:
            ch = span["text"]
            if ch == "":
                continue
            width = cell_width(ch)
            if ch != " ":
                if width == 2:
                    # 全角字符横向放大到两格（1em → 1.2em），避免右侧出现空隙
                    parts.append(
                        f'<g transform="translate({x:.2f} {y:.2f}) scale(1.2 1)">'
                        f'<text font-family="{font}" font-size="{FONT_SIZE:.1f}" fill="{span["fg"]}" '
                        f'x="0" y="0">{html.escape(ch)}</text></g>'
                    )
                else:
                    parts.append(
                        f'<text font-family="{font}" font-size="{FONT_SIZE:.1f}" fill="{span["fg"]}" '
                        f'x="{x:.2f}" y="{y:.2f}">{html.escape(ch)}</text>'
                    )
            x += width * CELL_W
    parts.append("</svg>")
    return "\n".join(parts)


def render_one(output: Path, screen: dict, subtitle: str) -> None:
    svg_path = Path(tempfile.mkstemp(suffix=".svg")[1])
    svg_path.write_text(build_svg(screen, subtitle), encoding="utf-8")
    output.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["rsvg-convert", "-f", "png", "-o", str(output), str(svg_path)],
        check=True,
    )
    svg_path.unlink(missing_ok=True)
    print(f"已生成 {output}")


def main() -> None:
    if not shutil.which("rsvg-convert"):
        sys.exit("缺少 rsvg-convert：brew install librsvg")
    if len(sys.argv) > 1:
        render_one(OUTPUT, run_preview(), "nezha — ~/engagements/acme-web")
        return
    docs = ROOT / "docs"
    render_one(docs / "demo.png", run_preview(), "nezha — ~/engagements/acme-web")
    render_one(docs / "commands.png", run_preview("--menu"), "nezha — / commands")
    render_one(docs / "models.png", run_preview("--models"), "nezha — /model")


if __name__ == "__main__":
    main()
