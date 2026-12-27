#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["mapbox-earcut==2.1.0", "numpy==2.5.5"]
# ///
"""Exercise corrections on a disposable copy of the TerraBake Honolulu package."""

import argparse
import gzip
import hashlib
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

from correct import apply, encode


def read(world, key):
    return json.loads(gzip.decompress((world / (key + ".json.gz")).read_bytes()))


def snapshot(world):
    return {
        p.relative_to(world): hashlib.sha256(p.read_bytes()).digest()
        for p in world.rglob("*")
        if p.is_file()
    }


def check(world, gaia):
    index = (world / "index.json").read_bytes()
    base = json.loads(index)
    nw, ne, sw, se = (
        "d100_-15787_2130",
        "d100_-15786_2130",
        "d100_-15787_2129",
        "d100_-15786_2129",
    )
    tile = read(world, nw)
    pier = next(f for f in tile["features"] if f["kind"] == "Harbor")
    building = next(f for f in tile["features"] if f["kind"] == "Building")
    n = tile["cells"]
    changes = [
        {
            "op": "name",
            "tile": nw,
            "id": pier["id"],
            "evidence": "manual",
            "part": 0,
            "name": "Test pier",
        },
        {
            "op": "visual",
            "evidence": "manual",
            "tile": nw,
            "id": pier["id"],
            "part": 0,
            "asset": {"Photogrammetry": "fixture.glb"},
        },
        {
            "op": "replace",
            "evidence": "estimated",
            "tile": nw,
            "to": se,
            "id": building["id"],
            "part": 0,
            "path": [
                [-157.859, 21.299, 1],
                [-157.858, 21.299, 1],
                [-157.858, 21.298, 1],
                [-157.859, 21.298, 1],
            ],
            "height": 12,
        },
        {
            "op": "add",
            "evidence": "manual",
            "tile": nw,
            "id": "fixture:1",
            "kind": "Bridge",
            "path": [[-157.864, 21.303, 0], [-157.864, 21.304, 0]],
            "offset_dm": [51, 63],
        },
        {"op": "elevation", "evidence": "manual", "tile": nw, "nodes": [[n, n, 1.25]]},
    ]
    patch = {
        "base_sha256": hashlib.sha256(index).hexdigest(),
        "source": {
            "id": "fixture",
            "version": "1",
            "acquired": "2026-12-26",
            "crs": "EPSG:4326",
            "datum": "MSL",
            "url": "local:fixture",
            "license": "test only",
            "attribution": "Gaia tests",
            "restrictions": "Do not publish",
            "coverage": "test",
            "resolution": "synthetic",
        },
        "changes": changes,
    }
    out = world / "corrections"
    overlay = apply(world, patch)
    first = snapshot(out)
    entries = {e["id"]: e for e in overlay["tiles"]}
    assert set(entries) == {nw, ne, sw, se} and len(first) == 9
    for key, i in [(nw, -1), (ne, -n - 1), (sw, n), (se, 0)]:
        t = read(out, key)
        assert t["heights"][i] == 1.25
        assert read(out / "fallback", key) == dict(t, features=[])
    features = read(out, nw)["features"]
    assert next(f for f in features if f["id"] == pier["id"]) == dict(
        pier, name="Test pier", visuals=[changes[1]["asset"], *pier["visuals"]]
    )
    assert features[-1]["offset_dm"] == [51, 63]
    moved = read(out, se)["features"][-1]
    assert moved["id"] == building["id"] and len(moved["roof"]) == 6
    assert moved["height_source"] == "estimated" and moved["source"] == "fixture"
    assert tile == read(world, nw) and index == (world / "index.json").read_bytes()
    assert apply(world, patch) == overlay and snapshot(out) == first
    for invalid in [
        dict(patch, base_sha256="stale"),
        dict(patch, source=dict(patch["source"], datum="MLLW")),
        dict(patch, changes=[*changes, dict(changes[-1], tile=se, nodes=[[0, 0, -1]])]),
        dict(patch, changes=[dict(changes[0], part=999)]),
        dict(patch, changes=[dict(changes[3], tile=ne)]),
    ]:
        try:
            apply(world, invalid)
        except ValueError:
            pass
        else:
            raise AssertionError(invalid)
        assert snapshot(out) == first
    print(
        "Four tile pairs reproduced exactly, five invalid patches rejected.", flush=True
    )
    if gaia:
        # Simulate the viewer's sparse merge in this disposable directory.
        for key in entries:
            for directory in [Path("."), Path("fallback")]:
                relative = directory / (key + ".json.gz")
                shutil.copyfile(out / relative, world / relative)
        base["sources"].extend(overlay["sources"])
        base["tiles"] = [entries.get(e["id"], e) for e in base["tiles"]]
        (world / "index.json").write_bytes(encode(base))
        subprocess.run([gaia, "validate", "--directory", str(world)], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--world", type=Path, default=Path("assets/world"))
    parser.add_argument(
        "--gaia",
        type=Path,
        help="Also run the Gaia validator on the temporary merged world",
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        copy = Path(tmp) / "copy"
        shutil.copytree(
            args.world, copy, ignore=shutil.ignore_patterns("corrections", "imagery")
        )
        check(copy, args.gaia)
