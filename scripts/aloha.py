#!/usr/bin/env python3
"""Emit a metadata-only patch from a matching staged OSM way after checking all four corners."""

import gzip
import hashlib
import json
import math
import sys
from pathlib import Path

world = Path(sys.argv[1] if len(sys.argv) > 1 else "assets/world")
key = "d100_-15787_2130"
target = "overture:2be66eb7-bae4-4914-8726-c3befac33999"
way = "osm:way:61956192"
index = (world / "index.json").read_bytes()
source = next(s for s in json.loads(index)["sources"] if s["id"] == "features")
staged = json.loads(Path("raw/sources.json").read_bytes())
record = next(s for s in staged if s["id"] == "features")
if source["version"] != record["version"] or source["acquired"] != record["acquired"]:
    raise ValueError("Staged OSM extract differs from package")
way_row = next(
    r for r in json.loads(Path("raw/features.json").read_bytes()) if r["id"] == way
)
with gzip.open(world / (key + ".json.gz")) as stream:
    (building,) = [f for f in json.load(stream)["features"] if f["id"] == target]
points = way_row["points"]
if (
    way_row["name"] != "Aloha Tower"
    or building["name"]
    or building["kind"] != "Building"
    or len(points) != 5
    or points[0] != points[-1]
    or len(building["path"]) != 4
    or building["height"] != way_row["height"]
):
    raise ValueError("Changed geometry or attributes, review match")
for p in building["path"]:
    nearest = min(range(4), key=lambda k: math.dist(points[k], [p["lon"], p["lat"]]))
    if math.dist(points[nearest], [p["lon"], p["lat"]]) * 112000 > 0.1:
        raise ValueError("Unmatched tower corner")
    points[nearest] = [0, 0]
print(
    json.dumps(
        {
            "base_sha256": hashlib.sha256(index).hexdigest(),
            "source": dict(
                source,
                id="tower-label",
                crs="EPSG:4326",
                datum="MSL",
                coverage="Aloha Tower name, OSM way 61956192",
                resolution="feature name only",
                url="https://www.openstreetmap.org/way/61956192",
            ),
            "changes": [
                {
                    "op": "name",
                    "tile": key,
                    "id": target,
                    "name": way_row["name"],
                    "evidence": "mapped",
                    "reference": way,
                }
            ],
        },
        indent=2,
    )
)
