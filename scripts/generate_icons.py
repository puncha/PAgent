#!/usr/bin/env python3
"""Generate PAgent's application and web icon assets from resources/app-icon.png.

App icon outputs (under resources/):
  pagent.ico           Windows executable icon (16-256 px, embedded via crates/cli/build.rs)
  pagent.icns          macOS app-bundle icon (16-1024 px, used by scripts/release.sh)

Web UI outputs (under web/public/):
  favicon.ico          Web UI favicon (16 / 32 / 48 px)
  icons/*.png          Web UI favicons, Apple Touch Icon, 192 / 512 + maskable icons
  site.webmanifest     Web app manifest (copied to dist/ by Vite)

Requires Python 3 and Pillow; only needed when regenerating icons.
"""

from __future__ import annotations

import argparse
import io
import json
import struct
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SOURCE = ROOT / "resources" / "app-icon.png"
DEFAULT_OUT = ROOT / "resources"

# Tight square around the artwork (source artwork bbox: 189,305 - 1344,1222).
# Centered on the artwork, leaves ~4% horizontal and ~14% vertical breathing room,
# and stays well clear of the lower-right corner of the source canvas.
ICON_BOX = (136, 134, 1396, 1394)
RESAMPLE = Image.Resampling.LANCZOS

EXE_ICO_SIZES = (16, 24, 32, 48, 64, 128, 256)
WEB_ICO_SIZES = (16, 32, 48)
ICNS_CHUNKS = (
    (b"icp4", 16),
    (b"icp5", 32),
    (b"icp6", 64),
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
    (b"ic10", 1024),
    (b"ic11", 32),  # 16@2x
    (b"ic12", 64),  # 32@2x
    (b"ic13", 256),  # 128@2x
    (b"ic14", 512),  # 256@2x
)

MANIFEST = {
    "id": "/",
    "name": "PAgent · 周计划",
    "short_name": "PAgent",
    "description": "本地优先的个人周计划：以 Markdown 任务文件为唯一数据源。",
    "lang": "zh-CN",
    "start_url": "/",
    "scope": "/",
    "display": "standalone",
    "background_color": "#f3ead8",
    "theme_color": "#f3ead8",
    "icons": [
        {
            "src": "/icons/icon-192.png",
            "sizes": "192x192",
            "type": "image/png",
            "purpose": "any",
        },
        {
            "src": "/icons/icon-512.png",
            "sizes": "512x512",
            "type": "image/png",
            "purpose": "any",
        },
        {
            "src": "/icons/icon-maskable-192.png",
            "sizes": "192x192",
            "type": "image/png",
            "purpose": "maskable",
        },
        {
            "src": "/icons/icon-maskable-512.png",
            "sizes": "512x512",
            "type": "image/png",
            "purpose": "maskable",
        },
    ],
}


def resize_square(image: Image.Image, size: int) -> Image.Image:
    return image.resize((size, size), RESAMPLE)


def png_bytes(image: Image.Image) -> bytes:
    buffer = io.BytesIO()
    image.save(buffer, format="PNG", optimize=True)
    return buffer.getvalue()


def edge_color(image: Image.Image) -> tuple[int, int, int]:
    """Average the outermost pixels so a padded canvas blends into the source."""
    width, height = image.size
    step_x = max(1, width // 32)
    step_y = max(1, height // 32)
    samples: list[tuple[int, int, int]] = []
    for x in range(0, width, step_x):
        samples.append(image.getpixel((x, 0)))
        samples.append(image.getpixel((x, height - 1)))
    for y in range(0, height, step_y):
        samples.append(image.getpixel((0, y)))
        samples.append(image.getpixel((width - 1, y)))
    count = len(samples)
    return tuple(round(sum(pixel[channel] for pixel in samples) / count) for channel in range(3))


def make_maskable(source: Image.Image, size: int, scale: float = 0.80) -> Image.Image:
    """Scale the artwork inside the 80% maskable safe zone and pad with paper color."""
    inner_size = round(size * scale)
    inner = resize_square(source, inner_size)
    canvas = Image.new("RGB", (size, size), edge_color(inner))

    feather = max(4, round(size * 0.035))
    mask = Image.new("L", (inner_size, inner_size), 0)
    mask_px = mask.load()
    for y in range(inner_size):
        ay = min(1.0, (y + 0.5) / feather, (inner_size - y - 0.5) / feather)
        for x in range(inner_size):
            ax = min(1.0, (x + 0.5) / feather, (inner_size - x - 0.5) / feather)
            mask_px[x, y] = round(255 * ay * ax)

    offset = (size - inner_size) // 2
    canvas.paste(inner, (offset, offset), mask)
    return canvas


def save_png(image: Image.Image, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path, format="PNG", optimize=True)


def save_ico(artwork: Image.Image, path: Path, sizes: tuple[int, ...]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    base = resize_square(artwork, max(sizes))
    base.save(path, format="ICO", sizes=[(size, size) for size in sizes])


def save_icns(artwork: Image.Image, path: Path) -> None:
    """Write a PNG-based .icns with standard and Retina chunk types (no iconutil)."""
    chunks = [
        (chunk_type, png_bytes(resize_square(artwork, size)))
        for chunk_type, size in ICNS_CHUNKS
    ]
    toc_size = 8 + 8 * len(chunks)
    body_size = toc_size + sum(8 + len(data) for _, data in chunks)
    total_size = 8 + body_size

    out = bytearray()
    out += b"icns" + struct.pack(">I", total_size)
    out += b"TOC " + struct.pack(">I", toc_size)
    for chunk_type, data in chunks:
        out += chunk_type + struct.pack(">I", 8 + len(data))
    for chunk_type, data in chunks:
        out += chunk_type + struct.pack(">I", 8 + len(data)) + data

    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(out)


def generate(source_path: Path, out_dir: Path) -> list[Path]:
    source = Image.open(source_path).convert("RGB")
    if source.width != source.height or source.width < 1024:
        raise SystemExit(f"source icon must be a square of at least 1024px, got {source.size}")

    artwork = source.crop(ICON_BOX)
    web_dir = ROOT / "web" / "public"
    icons_dir = web_dir / "icons"
    outputs: list[Path] = []

    # Application / CLI icons.
    exe_icon = out_dir / "pagent.ico"
    save_ico(artwork, exe_icon, EXE_ICO_SIZES)
    outputs.append(exe_icon)

    mac_icon = out_dir / "pagent.icns"
    save_icns(artwork, mac_icon)
    outputs.append(mac_icon)

    # Web UI icons.
    favicons = {size: resize_square(artwork, size) for size in WEB_ICO_SIZES}
    for size in (16, 32):
        path = icons_dir / f"favicon-{size}x{size}.png"
        save_png(favicons[size], path)
        outputs.append(path)

    favicon_ico = web_dir / "favicon.ico"
    favicon_ico.parent.mkdir(parents=True, exist_ok=True)
    favicons[48].save(
        favicon_ico,
        format="ICO",
        sizes=[(size, size) for size in WEB_ICO_SIZES],
    )
    outputs.append(favicon_ico)

    for name, size in (
        ("apple-touch-icon.png", 180),
        ("icon-192.png", 192),
        ("icon-512.png", 512),
    ):
        path = icons_dir / name
        save_png(resize_square(artwork, size), path)
        outputs.append(path)

    for size in (192, 512):
        path = icons_dir / f"icon-maskable-{size}.png"
        save_png(make_maskable(source, size), path)
        outputs.append(path)

    manifest_path = web_dir / "site.webmanifest"
    manifest_path.write_text(
        json.dumps(MANIFEST, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    outputs.append(manifest_path)
    return outputs


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=DEFAULT_SOURCE, help="square master PNG")
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT, help="resources directory")
    args = parser.parse_args()

    outputs = generate(args.source, args.out)
    for path in outputs:
        print(path.relative_to(ROOT) if path.is_relative_to(ROOT) else path)


if __name__ == "__main__":
    main()
