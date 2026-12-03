# /// script
# requires-python = ">=3.10"
# dependencies = ["resvg-py==0.5.0"]
# ///
"""Render Volty's app icons and documentation logo from the brand SVG."""

import struct
from pathlib import Path

from resvg_py import svg_to_bytes


ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "crates" / "volty-tray" / "assets"
ICON_SIZES = (16, 20, 24, 32, 48, 64, 128, 256)


def main() -> None:
    source = (ASSETS / "volty-icon.svg").read_text(encoding="utf-8")
    outputs = {
        ASSETS / "dashboard" / "brand.png": 96,
        ASSETS / "volty-favicon.png": 512,
        ROOT / "theme" / "favicon.png": 192,
        ROOT / "docs" / "icon.png": 512,
    }
    sizes = dict.fromkeys((*ICON_SIZES, *outputs.values()))
    pngs = {
        size: svg_to_bytes(
            svg_string=source, width=size, height=size, skip_system_fonts=True
        )
        for size in sizes
    }
    for path, size in outputs.items():
        path.write_bytes(pngs[size])

    directory = bytearray(struct.pack("<HHH", 0, 1, len(ICON_SIZES)))
    frame_offset = 6 + 16 * len(ICON_SIZES)
    for size in ICON_SIZES:
        # An ICO directory stores 256 as zero and allows PNG-encoded frames.
        dimension = size % 256
        frame_size = len(pngs[size])
        directory.extend(
            struct.pack(
                "<BBBBHHII", dimension, dimension, 0, 0, 1, 32, frame_size, frame_offset
            )
        )
        frame_offset += frame_size
    (ASSETS / "volty.ico").write_bytes(
        directory + b"".join(pngs[size] for size in ICON_SIZES)
    )


if __name__ == "__main__":
    main()
