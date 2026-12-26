#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["pyproj==3.8.0"]
# ///
"""Reproject every imported building exterior with PROJ and check native dumps."""
import csv
import json
import math
import os
from collections import defaultdict
from pathlib import Path
import subprocess

from pyproj import Transformer, proj_version_str

root = Path(__file__).resolve().parents[1]
upstream = Path(os.environ.get("TERRABAKE_DIR", root.parent.parent / "gaia-research/TerraBake"))
target = Path(os.environ.get("TERRA_TARGET", upstream / "target"))
data = upstream / "data/baked/honolulu"
metadata = json.loads((data / "set.json").read_text())
lon, lat = metadata["anchor"]
scale = metadata["unit_m"]
projection = Transformer.from_crs(
    "EPSG:4326", f"+proj=tmerc +lat_0={lat} +lon_0={lon} +k=1 +ellps=WGS84 +units=m",
    always_xy=True,
)
env = dict(os.environ, LD_LIBRARY_PATH=str(upstream / ".tools/duckdb"))
actual = defaultdict(list)
with (root / "raw/city.jsonl").open() as raw:
    for line in raw:
        feature = json.loads(line)
        if feature["kind"] == "building":
            actual[feature["id"].removeprefix("overture:")].extend(feature["points"])
errors = []
count = 0
tiles = sorted((data / "tiles").glob("*.city.parquet"))
for path in tiles:
    with path.with_suffix("").with_suffix(".ids.tsv").open() as sidecar:
        ids = {
            row["index"]: row["id"]
            for row in csv.DictReader(sidecar, delimiter="\t")
            if row["layer"] == "buildings"
        }
    if not ids:
        continue
    dump = subprocess.check_output(
        [target / "debug/terrabake", "dump", path], env=env, text=True
    )
    expected = defaultdict(list)
    for line in dump.splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "layer" and fields[1] != "buildings":
            break
        if fields[0] == "feature":
            key = ids[fields[1]]
        elif fields[0] == "part":
            exterior = fields[1] == "outer"
        elif fields[0] == "vertex" and exterior:
            expected[key].append((int(fields[1]) * scale, int(fields[2]) * scale))
    if set(expected) != set(ids.values()):
        raise ValueError(f"missing source building exterior in {path}")
    for key, xy in expected.items():
        points = actual.pop(key)
        projected = projection.itransform(points, errcheck=True)
        errors.extend(math.dist(a, b) for a, b in zip(xy, projected, strict=True))
        count += 1
if actual or not errors or not all(math.isfinite(e) for e in errors):
    raise ValueError("inconsistent coverage or invalid projected coordinate")
rms = math.sqrt(math.fsum(e * e for e in errors) / len(errors))
print(f"PROJ {proj_version_str}, {count} buildings, {len(errors)} exterior vertices")
print(f"Horizontal residual m, RMS {rms:.6g}, max {max(errors):.6g}")
if max(errors) > 0.001:
    raise ValueError("projected position mismatch over 1 mm")
