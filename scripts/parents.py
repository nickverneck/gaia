#!/usr/bin/env python3
"""Group 2×2 siblings into one visual-only preview, retaining all border vertices."""

import gzip
import json
import sys
from pathlib import Path

world = Path(sys.argv[1] if len(sys.argv) > 1 else "assets/world")
index = world / "index.json"
manifest = json.loads(index.read_bytes())
parents = world / "parents"
parents.mkdir(exist_ok=True)
groups = {}
for i, entry in enumerate(manifest["tiles"]):
    _, x, y = entry["id"].split("_")
    groups.setdefault((int(x) // 2, int(y) // 2), []).append(i)

size = 0
manifest["parents"] = list(groups.values())
for i, members in enumerate(manifest["parents"]):
    payload = []
    for child in members:
        name = manifest["tiles"][child]["id"]
        with gzip.open(world / "fallback" / (name + ".json.gz")) as f:
            t = json.load(f)
        n = t["cells"]
        assert n % 4 == 0 and 4 <= n <= 256

        # Mirror the step-4 fan in gaia-core. Exclude unreferenced interior samples.
        def used(x, y, n=n):
            return (
                x in (0, n)
                or y in (0, n)
                or x % 4 == y % 4 == 0
                or (x % 4 == y % 4 == 2 and min(x, y, n - x, n - y) == 2)
            )

        payload.append(
            [
                v if used(k % (n + 1), k // (n + 1)) else None
                for k, v in enumerate(t["heights"])
            ]
        )
    data = gzip.compress(
        json.dumps(payload, separators=(",", ":")).encode(), compresslevel=6, mtime=0
    )
    (parents / f"{i}.json.gz").write_bytes(data)
    size += len(data)
tmp = index.with_suffix(".tmp")
tmp.write_text(json.dumps(manifest, separators=(",", ":"), ensure_ascii=False))
tmp.replace(index)
print(len(groups), "preview groups,", size, "bytes")
