#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["mapbox-earcut==2.1.0", "numpy==2.5.5"]
# ///
"""Apply a versioned, sparse correction overlay to a Gaia d100 world. See docs/corrections.md."""

import argparse
import gzip
import hashlib
import json
import re
import tempfile
from datetime import date
from pathlib import Path

import mapbox_earcut
import numpy as np

KINDS = {
    "Landmark",
    "Building",
    "Road",
    "Bridge",
    "Harbor",
    "Water",
    "Vegetation",
    "Other",
}
ASSETS = {
    "TexturedMesh",
    "Photogrammetry",
    "GaussianSplat",
    "NeuralRadianceField",
    "Custom",
}


def check(ok, message):
    if not ok:
        raise ValueError(message)


def number(x, limit):
    return type(x) in (int, float) and abs(x) <= limit


def validate_source(source, base):
    for key in [
        "id",
        "version",
        "acquired",
        "license",
        "attribution",
        "restrictions",
        "coverage",
        "resolution",
        "crs",
        "datum",
        "url",
    ]:
        check(
            isinstance(source.get(key), str) and source[key].strip(),
            f"missing source.{key}",
        )
    date.fromisoformat(source["acquired"])
    check(source["crs"] == "EPSG:4326", "expected EPSG:4326")
    check(source["id"] not in {s["id"] for s in base["sources"]}, "duplicate source ID")
    check("bc1" not in source, "imagery overlays are separate")
    for key in ("horizontal_accuracy_m", "vertical_accuracy_m"):
        accuracy = source.get(key)
        check(
            accuracy is None or (number(accuracy, 1e8) and accuracy >= 0),
            f"invalid {key}",
        )


def feature(edit, source, previous):
    """Replacement paths include all rings and explicit ground anchors in MSL."""
    kind = edit.get("kind", previous.get("kind"))
    check(kind in KINDS, "invalid kind")
    points = edit["path"]
    check(
        len(points) >= (1 if kind in {"Landmark", "Vegetation", "Other"} else 2),
        "short path",
    )
    path = []
    for lon, lat, h in points:
        check(
            number(lon, 180) and number(lat, 90) and number(h, 12000), "invalid point"
        )
        path.append({"lat": lat, "lon": lon, "h": h})
    holes = edit.get("holes", [])
    check(isinstance(holes, list), "invalid holes")
    roof = []
    if kind == "Building":
        ends = [*holes, len(points)]
        for i, j in zip([0, *holes], ends):
            check(
                type(j) is int
                and i + 3 <= j <= len(points)
                and points[i][:2] != points[j - 1][:2],
                "invalid open ring",
            )
        xy = np.array(points, dtype=np.float64)[:, :2]
        roof = mapbox_earcut.triangulate_float64(
            xy, np.array(ends, dtype=np.uint32)
        ).tolist()
        check(roof, "empty roof")
    else:
        check(not holes, "holes require Building")
    grade = edit.get("offset_dm", [])
    check(isinstance(grade, list), "invalid offsets")
    check(
        not grade
        or len(grade) == len(path)
        and all(type(x) is int and abs(x) < 120000 for x in grade),
        "invalid offsets",
    )
    height = edit.get("height", previous.get("height"))
    check(height is None or number(height, 12000) and height > 0, "invalid height")
    name = edit.get("name", previous.get("name", ""))
    check(isinstance(name, str), "invalid name")
    return {
        "id": edit["id"],
        "kind": kind,
        "name": name,
        "path": path,
        "holes": holes,
        "roof": roof,
        "offset_dm": grade,
        "height": height,
        "source": source["id"],
        "height_source": previous.get("height_source", "unknown")
        if "height" not in edit
        else edit["evidence"],
        "visuals": previous.get("visuals", ["ProceduralMesh"]),
        "max_step": 4,
    }


def encode(obj):
    return json.dumps(
        obj, allow_nan=False, sort_keys=True, separators=(",", ":")
    ).encode()


def include_feature(entry, f):
    # Retain the old conservative bounds and enlarge for new geometry. A path
    # along a meridian then a parallel costs at most 112 km per degree on WGS84.
    center = entry["center"]
    height = max(f["height"] or 6.0, max(map(abs, f["offset_dm"]), default=0) * 0.1)
    for p in f["path"]:
        span = abs(p["lon"] - center["lon"])
        dist = 112000 * (min(span, 360 - span) + abs(p["lat"] - center["lat"]))
        entry["radius"] = max(entry["radius"], dist + abs(p["h"]) + height + 12)
        entry["top"] = max(entry["top"], max(p["h"], 0) + height)


def publish(out, entry, tile):
    name = entry["id"] + ".json.gz"
    raw = encode(tile)
    check(len(raw) <= 32 * 1024**2, "tile exceeds Gaia limit")
    data = gzip.compress(raw, compresslevel=1, mtime=0)
    (out / name).write_bytes(data)
    (out / "fallback" / name).write_bytes(
        gzip.compress(encode(dict(tile, features=[])), compresslevel=1, mtime=0)
    )
    return dict(entry, bytes=len(data))


def apply(world, patch):
    raw = (world / "index.json").read_bytes()
    base = json.loads(raw)
    check(
        hashlib.sha256(raw).hexdigest() == patch["base_sha256"],
        "base index hash mismatch",
    )
    source = patch["source"]
    validate_source(source, base)
    entries = {e["id"]: e for e in base["tiles"]}
    dirty = {}
    nodes = {}
    added = set()

    def load(key):
        check(
            key in entries and re.fullmatch(r"d100_-?\d+_-?\d+", key),
            "unknown d100 tile",
        )
        if key not in dirty:
            data = (world / (key + ".json.gz")).read_bytes()
            check(len(data) == entries[key]["bytes"], "tile length mismatch")
            tile = json.loads(gzip.decompress(data))
            check(tile["datum"] == source["datum"], "vertical datum mismatch")
            dirty[key] = tile
        return dirty[key]

    def elevation(key, x, y, h):
        n = load(key)["cells"]
        check(
            all(type(v) is int and 0 <= v <= n for v in (x, y)) and number(h, 12000),
            "invalid terrain node",
        )
        _, west, south = key.split("_")
        # The four possible owners share one value at a grid corner.
        for dx in [0, -1] if x == 0 else [0, 1] if x == n else [0]:
            for dy in [0, 1] if y == 0 else [0, -1] if y == n else [0]:
                w = (int(west) + dx + 18000) % 36000 - 18000
                other = f"d100_{w}_{int(south) + dy}"
                if other not in entries:
                    continue
                tile = load(other)
                check(tile["cells"] == n, "mixed grid spacing")
                i = (y + dy * n) * (n + 1) + x - dx * n
                check(
                    nodes.setdefault((other, i), h) == h,
                    "conflicting shared elevations",
                )
                tile["heights"][i] = h
                entry = entries[other]
                entry["top"] = max(entry["top"], h)
                entry["radius"] = max(entry["radius"], 800 + abs(h))

    for edit in patch["changes"]:
        key = edit["tile"]
        op = edit["op"]
        check(
            edit["evidence"] in {"surveyed", "mapped", "estimated", "manual"},
            "invalid evidence",
        )
        if op == "elevation":
            check(edit["nodes"], "missing terrain nodes")
            for node in edit["nodes"]:
                elevation(key, *node)
            continue
        items = load(key)["features"]
        ident = edit["id"]
        check(isinstance(ident, str) and ident, "missing feature ID")
        matches = [i for i, f in enumerate(items) if f["id"] == ident]
        previous = {}
        if op == "add":
            check(
                ident.startswith(source["id"] + ":")
                and not matches
                and ident not in added
                and "to" not in edit,
                "add needs a fresh namespaced ID in its destination tile",
            )
            added.add(ident)
        else:
            part = edit.get("part", 0 if len(matches) == 1 else None)
            check(
                type(part) is int and 0 <= part < len(matches),
                "unknown feature or ambiguous part",
            )
            index = matches[part]
            previous = items[index]
            if op == "name":
                check(isinstance(edit.get("name"), str) and edit["name"].strip(), "empty name")
                previous["name"] = edit["name"]
                continue
            if op == "visual":
                asset = edit["asset"]
                check(
                    isinstance(asset, dict)
                    and len(asset) == 1
                    and next(iter(asset)) in ASSETS,
                    "invalid visual",
                )
                url = next(iter(asset.values()))
                check(isinstance(url, str) and url.strip(), "empty asset reference")
                previous["visuals"] = [asset] + [
                    v for v in previous["visuals"] if v != asset
                ]
                continue
            check(op == "replace", "unknown operation")
        f = feature(edit, source, previous)
        dest = edit.get("to", key)
        b = entries[dest]["bounds"]
        p = f["path"][0]
        check(
            b["west"] <= p["lon"] <= b["east"] and b["south"] <= p["lat"] <= b["north"],
            "first vertex outside owner",
        )
        include_feature(entries[dest], f)
        if previous and key == dest:
            items[index] = f
        else:
            if previous:
                items.pop(index)
            load(dest)["features"].append(f)

    check(dirty, "empty overlay")
    output = world / "corrections"
    check(
        not output.is_symlink() and not (output / "fallback").is_symlink(),
        "unsafe output",
    )
    with tempfile.TemporaryDirectory(dir=world) as temp:
        stage = Path(temp)
        (stage / "fallback").mkdir()
        changed = [publish(stage, entries[key], dirty[key]) for key in sorted(dirty)]
        overlay = {
            "start": base["start"],
            "profile": base["profile"],
            "tiles": changed,
            "sources": [source],
            "base_sha256": patch["base_sha256"],
            "changes": patch["changes"],
        }
        (stage / "index.json").write_bytes(encode(overlay))
        (output / "fallback").mkdir(parents=True, exist_ok=True)
        for f in stage.rglob("*.json.gz"):
            f.replace(output / f.relative_to(stage))
        (stage / "index.json").replace(output / "index.json")
    return overlay


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("patch", type=Path)
    parser.add_argument("--world", type=Path, default=Path("assets/world"))
    args = parser.parse_args()
    try:
        overlay = apply(args.world, json.loads(args.patch.read_bytes()))
    except (OSError, KeyError, ValueError, TypeError) as exc:
        parser.error(str(exc))
    print(
        f"Published {len(overlay['tiles'])} tile pairs under {args.world / 'corrections'}"
    )
