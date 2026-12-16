#!/usr/bin/env python3
"""Writes the licences of everything built into the app into one text file.

Each text appears once, followed by the crates that come with it. Crates whose package has no
licence file are listed with the name of their licence, whose text is in the file anyway.

    python3 packaging/licences.py LICENCES.txt
"""
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
STARTS = ("LICEN", "COPYING", "NOTICE", "UNLICENSE")


def texts(folder):
    for f in sorted(folder.iterdir()):
        if f.is_file() and f.name.upper().startswith(STARTS):
            yield f.read_text("utf-8", "replace").strip()


def main(to):
    out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout
    holders, bare = {}, []
    for p in json.loads(out)["packages"]:
        if not p["source"]:
            continue
        folder = pathlib.Path(p["manifest_path"]).parent
        own = list(texts(folder))
        if p["name"] == "openh264-sys2":
            # Cisco's own, in the source the crate carries.
            own += texts(folder / "upstream")
            assert own, "OpenH264's licence has moved"
        name = f"{p['name']} {p['version']}"
        for text in own:
            holders.setdefault(text, []).append(name)
        if not own:
            who = ", ".join(p["authors"]) or p["repository"] or "its authors"
            bare.append(f"{name}, by {who}: {p['license']}")
    for font in sorted(ROOT.glob("crates/*/assets/**/OFL-*.txt")):
        holders.setdefault(font.read_text("utf-8").strip(), []).append(font.stem.removeprefix("OFL-"))

    line = "=" * 78
    parts = ["Work of others in Sky Toybox, and the terms it comes under.\nTHIRD-PARTY.md says what the main parts are used for."]
    parts += [f"{line}\n" + "\n".join(sorted(names)) + f"\n{line}\n\n{text}" for text, names in sorted(holders.items(), key=lambda h: sorted(h[1]))]
    parts.append(f"{line}\nWithout a text of their own in the package\n{line}\n\n" + "\n".join(sorted(bare)))
    pathlib.Path(to).write_text("\n\n".join(parts) + "\n", "utf-8")


main(sys.argv[1])
