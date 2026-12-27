#!/usr/bin/env python3
"""Alternate two local Gaia release binaries on the same prepared world (Linux)."""

import argparse
import json
import os
import pathlib
import re
import statistics
import subprocess
import tempfile
import time


def measure(binary, cli):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GAIA_")}
    cmd = [binary]
    if cli:
        cmd.append("benchmark")
    else:
        env.update(GAIA_UNCAPPED="1", GAIA_TRAVERSE="1")
    with (
        tempfile.TemporaryFile() as log,
        subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT, env=env) as child,
    ):
        deadline = time.monotonic() + 120
        while True:
            pid, status, usage = os.wait4(child.pid, os.WNOHANG)
            if pid:
                child.returncode = os.waitstatus_to_exitcode(status)
                break
            if time.monotonic() > deadline:
                child.kill()
                raise TimeoutError(binary)
            time.sleep(0.05)
        log.seek(0)
        output = log.read().decode()
        if child.returncode:
            raise RuntimeError(output)
    stats = {
        "peak_rss_kib": usage.ru_maxrss,
        "cpu_s": round(usage.ru_utime + usage.ru_stime, 3),
    }
    if cli:
        for key, med, p95, p99, maximum in re.findall(
            r"^(decode|mesh step [124]) ms/tile median (\S+) p95 (\S+) p99 (\S+) max (\S+)",
            output,
            re.MULTILINE,
        ):
            for name, value in zip(
                ["median", "p95", "p99", "max"], [med, p95, p99, maximum]
            ):
                stats[f"{key}_{name}_ms"] = float(value)
        if len(stats) != 18:
            raise RuntimeError(output)
    else:
        frames = re.search(
            r"360 frames, 3600 m east, .*median/p95/p99/max ([\d./]+) ms", output
        )
        loads = re.search(
            r"(\d+) completed loads, (\d+) evictions, (\d+) LOD rebuilds, 0 failures, 0 fallback tiles",
            output,
        )
        if not frames or not loads:
            raise RuntimeError(output)
        stats.update(
            zip(
                ["median_ms", "p95_ms", "p99_ms", "max_ms"],
                map(float, frames[1].split("/")),
                strict=True,
            )
        )
        stats.update(
            zip(
                ["loads", "evictions", "rebakes"], map(int, loads.groups()), strict=True
            )
        )
    return stats


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("before", type=pathlib.Path)
    p.add_argument("after", type=pathlib.Path)
    p.add_argument(
        "--cli",
        action="store_true",
        help="Compare gaia benchmark instead of the viewer",
    )
    p.add_argument("--runs", type=int, default=5)
    args = p.parse_args()
    if args.runs < 1:
        p.error("--runs must be positive")
    builds = [("before", args.before.resolve()), ("after", args.after.resolve())]
    os.chdir(pathlib.Path(__file__).resolve().parents[1])
    results = {key: [] for key, _ in builds}
    for n in range(args.runs):
        for key, binary in builds:
            stats = measure(binary, args.cli)
            results[key].append(stats)
            print(json.dumps(dict(build=key, run=n + 1, **stats)), flush=True)
        builds.reverse()
    for key, samples in results.items():
        median = {k: statistics.median(s[k] for s in samples) for k in samples[0]}
        print(json.dumps(dict(build=key, run="median", **median)))


if __name__ == "__main__":
    main()
