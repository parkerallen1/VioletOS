#!/usr/bin/env python3
"""The AAC app's pictures: apps/open/aac/symbols/symbols.bin from the Mulberry Symbols.

    python3 tools/aac_symbols.py        (on a Mac: AppKit draws the SVGs)

symbols.txt says which symbols, in which order. The SVGs named there are fetched once from
release 3.6.1 of the set into build/aac-symbols. The pictures stay under the set's own
licence, CC BY-SA 4.0 (apps/open/aac/symbols/LICENSE.txt).

symbols.bin: "AACS", the count and the side as u16, count + 1 offsets as u32 (from the start
of the file), then each picture as a zlib stream of side x side RGBA. Little endian.
"""
import struct
import subprocess
import urllib.parse
import urllib.request
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HERE = ROOT / "apps/open/aac/symbols"
WORK = ROOT / "build/aac-symbols"
SOURCE = "https://cdn.jsdelivr.net/gh/mulberrysymbols/mulberry-symbols@3.6.1/EN/"
SIDE = 128


def fetch(name):
    path = WORK / f"{name}.svg"
    if not path.exists():
        with urllib.request.urlopen(SOURCE + urllib.parse.quote(path.name), timeout=30) as reply:
            path.write_bytes(reply.read())
    return path


def main():
    rows = [line.split("|") for line in (HERE / "symbols.txt").read_text().splitlines() if line and line[0] != "#"]
    names = [row[2] for row in rows]
    WORK.mkdir(parents=True, exist_ok=True)
    with ThreadPoolExecutor(12) as pool:
        paths = list(pool.map(fetch, names))
    subprocess.run(["swift", ROOT / "tools/aac_symbols.swift", str(SIDE), WORK, *paths], check=True)
    pictures = [zlib.compress((WORK / f"{name}.rgba").read_bytes(), 9) for name in names]
    at = 8 + 4 * (len(names) + 1)
    offsets = [at]
    for picture in pictures:
        at += len(picture)
        offsets.append(at)
    data = b"AACS" + struct.pack("<HH", len(names), SIDE) + struct.pack(f"<{len(offsets)}I", *offsets) + b"".join(pictures)
    (HERE / "symbols.bin").write_bytes(data)
    print(f"{len(names)} symbols, {len(data)} bytes")


if __name__ == "__main__":
    main()
