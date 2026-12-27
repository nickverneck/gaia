#!/usr/bin/env python3
"""Compare visual selection while checking deterministic and physical invariants."""

import collections
import gzip
import json
import os
import pathlib
import subprocess
import tempfile

os.chdir(pathlib.Path(__file__).resolve().parents[1])
subprocess.run(
    ["cargo", "build", "--release", "--locked", "-p", "gaia-cli"], check=True
)
meta = json.loads(
    subprocess.check_output(["cargo", "metadata", "--no-deps", "--format-version", "1"])
)
target = pathlib.Path(meta["target_directory"])
gaia = target / "release" / "gaia"


def bake(directory, profile):
    print(profile, flush=True)
    subprocess.run(
        [
            "python3",
            "scripts/terra-time.py",
            gaia,
            "bake",
            "--directory",
            directory,
            "--profile",
            profile,
        ],
        check=True,
    )
    print(
        "package bytes",
        sum(p.stat().st_size for p in directory.rglob("*") if p.is_file()),
        flush=True,
    )


def assert_same_physics(base, other):
    steps = collections.Counter()
    for path in sorted(base.glob("*.json.gz")):
        a, b = [
            json.loads(gzip.decompress(p.read_bytes()))
            for p in (path, other / path.name)
        ]
        for tile in (a, b):
            for feature in tile["features"]:
                step = feature.pop("max_step")
                if tile is a:
                    assert step == 4
                else:
                    steps[step] += 1
        assert a == b, path
    print(
        "Only max_step varies across decoded tiles", sorted(steps.items()), flush=True
    )


with tempfile.TemporaryDirectory(dir=target) as temp:
    root = pathlib.Path(temp)
    for name in ["conventional", "maritime", "visibility"]:
        dest = root / name
        bake(dest, name)
        for command in ["validate", "benchmark"]:
            subprocess.run([gaia, command, "--directory", dest], check=True)
        if name != "conventional":
            assert_same_physics(root / "conventional", dest)
    bake(root / "repeat", "visibility")
    first, second = root / "visibility", root / "repeat"
    files = {p.relative_to(first) for p in first.rglob("*") if p.is_file()}
    assert files == {p.relative_to(second) for p in second.rglob("*") if p.is_file()}
    for file in files:
        assert (first / file).read_bytes() == (second / file).read_bytes(), file
    print("Visibility rebake byte-identical")
