#!/usr/bin/env python3
"""Makes assets/icon.png, icon.ico and icon.icns, and the pictures in packaging/ios, from
assets/icon.svg. Needs rsvg-convert.

    packaging/icon.py

Android's icon is drawn by packaging/android/res/drawable and not made here.
"""
import pathlib
import struct
import subprocess

ASSETS = pathlib.Path(__file__).resolve().parent.parent / "assets"
SVG = (ASSETS / "icon.svg").read_text()


def png(svg, size):
    return subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size)],
                          input=svg.encode(), stdout=subprocess.PIPE, check=True).stdout


def for_macos():
    """Apple's grid: a square of 824 with corners of 185 in a canvas of 1024, with a soft shadow."""
    inner = SVG[SVG.index(">") + 1:SVG.rindex("</svg>")].replace('rx="112"', 'rx="115" filter="url(#shadow)"')
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><defs>'
            '<filter id="shadow" x="-20%" y="-20%" width="140%" height="140%">'
            '<feDropShadow dx="0" dy="7" stdDeviation="8" flood-opacity="0.3"/></filter></defs>'
            f'<g transform="translate(100 100) scale({824 / 512})">{inner}</g></svg>')


def for_ios():
    """The whole square: the system rounds the corners itself."""
    return SVG.replace(' rx="112"', "")


def ico(sizes):
    pictures = [png(SVG, size) for size in sizes]
    head, at = struct.pack("<3H", 0, 1, len(sizes)), 6 + 16 * len(sizes)
    for size, data in zip(sizes, pictures):
        # A side of 256 is written as 0.
        head += struct.pack("<4B2H2I", size % 256, size % 256, 0, 0, 1, 32, len(data), at)
        at += len(data)
    return head + b"".join(pictures)


def icns(kinds):
    svg = for_macos()
    body = b"".join(kind + struct.pack(">I", len(data) + 8) + data
                    for kind, data in ((kind, png(svg, size)) for kind, size in kinds))
    return b"icns" + struct.pack(">I", len(body) + 8) + body


(ASSETS / "icon.png").write_bytes(png(SVG, 256))
(ASSETS / "icon.ico").write_bytes(ico([16, 24, 32, 48, 64, 128, 256]))
(ASSETS / "icon.icns").write_bytes(icns([(b"ic11", 32), (b"ic12", 64), (b"ic07", 128), (b"ic08", 256),
                                         (b"ic13", 256), (b"ic09", 512), (b"ic14", 512), (b"ic10", 1024)]))

CATALOGUE = ASSETS.parent / "packaging/ios/Assets.xcassets"
(CATALOGUE / "AppIcon.appiconset/icon.png").write_bytes(png(for_ios(), 1024))
# 120 points on the launch screen.
for scale in (2, 3):
    (CATALOGUE / f"Launch.imageset/launch@{scale}x.png").write_bytes(png(SVG, 120 * scale))
