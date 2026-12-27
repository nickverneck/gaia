#!/usr/bin/env python3
"""Run an optimized capture and traversal. Sample per-process graphics memory on NVIDIA."""

import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time

root = pathlib.Path(__file__).resolve().parents[1]
os.chdir(root)
subprocess.run(
    ["cargo", "build", "--release", "--locked", "-p", "gaia-bevy"], check=True
)
meta = json.loads(
    subprocess.check_output(["cargo", "metadata", "--no-deps", "--format-version", "1"])
)
binary = pathlib.Path(meta["target_directory"]) / "release" / "gaia-bevy"
artifacts = root / "raw" / "captures"
artifacts.mkdir(parents=True, exist_ok=True)

cases = {
    "desktop": {},
    "traverse": {"TRAVERSE": 1},
    "sea": {"SEA": 1},
    "lod": {"LOD": 1},
}
if "--compare" in sys.argv:
    artifacts = artifacts / "comparison"
    artifacts.mkdir(exist_ok=True)
    cases = {
        "full": {},
        "jpeg": {"COMPRESSED": 0},
        "city": {"CITY": 1},
        "sea": {"SEA": 1},
        "traverse": {"TRAVERSE": 1},
    }
    for layer in ["IMAGERY", "FACADES", "VEGETATION", "ADVANCED", "MARITIME"]:
        cases["no-" + layer.lower()] = {layer: 0}
    if (root / "assets/southeast/index.json").exists():
        cases["extended"] = {"DIRECTORY": "southeast"}
        cases["east"] = {"DIRECTORY": "southeast", "EAST": 1}
    for flags in cases.values():
        flags["UNCAPPED"] = 1
    cases["sync"] = {}
    cases["sync-traverse"] = {"TRAVERSE": 1}
for label, flags in cases.items():
    env = {k: v for k, v in os.environ.items() if not k.startswith("GAIA_")}
    if "TRAVERSE" not in flags:
        env["GAIA_CAPTURE"] = str(artifacts / (label + ".png"))
    env.update({"GAIA_" + key: str(v) for key, v in flags.items()})
    print("case", label, flush=True)
    with subprocess.Popen([binary], env=env) as child:
        vram = []
        start = time.monotonic()
        while True:
            if shutil.which("nvidia-smi"):
                table = subprocess.run(
                    ["nvidia-smi"], check=False, capture_output=True, text=True
                ).stdout
                match = re.search(rf"\b{child.pid}\s+[GC+]+\s+.*?\s(\d+)MiB", table)
                if match:
                    vram.append(int(match[1]))
            pid, status, info = os.wait4(child.pid, os.WNOHANG)
            if pid:
                child.returncode = os.waitstatus_to_exitcode(status)
                print(
                    "Peak RSS KiB",
                    info.ru_maxrss,
                    "sampled GPU MiB",
                    max(vram, default=None),
                    "process CPU s",
                    round(info.ru_utime + info.ru_stime, 3),
                    "wall s",
                    round(time.monotonic() - start, 3),
                    flush=True,
                )
                if child.returncode:
                    sys.exit(child.returncode)
                break
            if time.monotonic() - start > 120:
                child.terminate()
                raise TimeoutError(label)
            time.sleep(0.2)
