#!/usr/bin/env python3
"""Validate retained preview samples, shared perimeters and the common regional DEM."""

import gzip
import json
from pathlib import Path

base = Path("assets/world")
extended = Path("assets/southeast")


def terrain(root, name):
    with gzip.open(root / "fallback" / f"{name}.json.gz") as stream:
        return json.load(stream)


def check(root):
    manifest = json.loads((root / "index.json").read_bytes())
    all_ids = []
    for i, members in enumerate(manifest["parents"]):
        with gzip.open(root / "parents" / f"{i}.json.gz") as f:
            patches = json.load(f)
        for j, preview in zip(members, patches, strict=True):
            all_ids.append(j)
            name = manifest["tiles"][j]["id"]
            tile = terrain(root, name)
            h = tile["heights"]
            n = tile["cells"]
            if root != base and (base / "fallback" / f"{name}.json.gz").exists():
                assert h == terrain(base, name)["heights"], name
            assert len(h) == len(preview) == (n + 1) ** 2
            for k, z in enumerate(h):
                y, x = divmod(k, n + 1)
                if preview[k] is not None or x in (0, n) or y in (0, n):
                    assert z == preview[k]
    assert sorted(all_ids) == list(range(len(manifest["tiles"])))
    print(
        root,
        len(all_ids),
        "terrain previews matched all source samples and perimeter nodes",
    )
    files = [p for p in root.rglob("*") if p.is_file() and "corrections" not in p.parts]
    print(
        "package bytes",
        sum(p.stat().st_size for p in files),
        "without BC1",
        sum(p.stat().st_size for p in files if p.suffix != ".dds"),
    )


check(base)
if (extended / "index.json").is_file():
    check(extended)
