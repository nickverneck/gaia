#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5","pillow==13.0.0","pyproj==3.8.0"]
# ///
"""Check the Honolulu z15 elevation bake directly against source RGB pixels."""
import json
import os
from pathlib import Path
import subprocess
import zlib

import numpy as np
from PIL import Image
from pyproj import Transformer

root = Path(__file__).resolve().parents[1]
upstream = Path(os.environ.get("TERRABAKE_DIR", root.parent.parent / "gaia-research/TerraBake"))
target = Path(os.environ.get("TERRA_TARGET", upstream / "target"))
data = upstream / "data/baked/honolulu"
meta = json.loads((data / "set.json").read_text())
lon, lat = meta["anchor"]
unproject = Transformer.from_crs(
    f"+proj=tmerc +lat_0={lat} +lon_0={lon} +k=1 +ellps=WGS84 +units=m",
    "EPSG:4326", always_xy=True,
)
raw = upstream / "data/raw/honolulu/terrain"
report = json.loads((data / "terrain.report.json").read_text())
manifest = raw / report["provider"]["fetched"] / "manifest.json"
images = json.loads(manifest.read_text())["tiles"]
west = min(t["x"] for t in images)
north = min(t["y"] for t in images)
width = 512 * (max(t["x"] for t in images) + 1 - west)
height = 512 * (max(t["y"] for t in images) + 1 - north)
pixels = np.full((height, width), np.nan, dtype=np.float32)
for tile in images:
    if tile["zoom"] != 15 or tile["level"] != "mapterhorn":
        raise ValueError("expected Honolulu single-level z15 Mapterhorn source")
    x, y = (tile["x"] - west) * 512, (tile["y"] - north) * 512
    with Image.open(manifest.parent / tile["file"]) as image:
        r, g, b = np.asarray(image.convert("RGB"), dtype=np.float32).transpose(2, 0, 1)
        pixels[y:y+512, x:x+512] = r * 256 + g + b / 256 - 32768

env = dict(os.environ, LD_LIBRARY_PATH=str(upstream / ".tools/duckdb"))
tiles = sorted((data / "tiles").glob("*.terrain.parquet"))
if not tiles or len(tiles) != report["tiles"]:
    raise ValueError("incomplete terrain set")
axis = np.arange(0, 1001, 5)
largest = squared = count = 0
for path in tiles:
    i, j = map(int, path.name.split(".")[0].split("_"))
    lon, lat = unproject.transform(*np.meshgrid(1000*i + axis, 1000*j + axis))
    x = ((lon + 180) / 360 * 32768 - west) * 512 - 0.5
    y = ((1 - np.arcsinh(np.tan(np.radians(lat))) / np.pi) * 16384 - north) * 512 - 0.5
    if not (0 <= x.min() <= x.max() < width - 1 and 0 <= y.min() <= y.max() < height - 1):
        raise ValueError("insufficient source extent")
    k, l = x.astype(int), y.astype(int)
    u, v = x-k, y-l
    z = ((1-v)*((1-u)*pixels[l,k] + u*pixels[l,k+1])
         + v*((1-u)*pixels[l+1,k] + u*pixels[l+1,k+1]))
    if not np.isfinite(z).all():
        raise ValueError("missing source pixels")
    quantized = (np.sign(z) * np.floor(abs(z)*10+0.5)).astype("<i4")
    dump = subprocess.check_output(
        [target / "debug/terrabake", "dump", path], env=env, text=True
    )
    expected = int(dump.split(" crc32 ")[-1].split()[0])
    if zlib.crc32(quantized.tobytes()) != expected:
        raise ValueError(f"height checksum mismatch {path.name}")
    err = z - quantized / 10
    largest = max(largest, abs(err).max())
    squared += (err**2).sum()
    count += err.size
print(f"{len(tiles)} tiles, {count} samples including shared borders")
print(f"Height quantization m, RMS {(squared/count)**0.5:.6g}, max {largest:.6g}")
