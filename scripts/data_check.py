#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5","rasterio==1.5.2","pyproj==3.8.0","matplotlib==3.11.2"]
# ///
"""Compare the Honolulu preparation with the source GeoTIFF and external controls."""

import argparse
import gzip
import json
from pathlib import Path

import numpy as np
import rasterio
from pyproj import Geod, Transformer

RAW = Path(__file__).resolve().parents[1] / "raw"
GEOD = Geod(ellps="WGS84")
# See docs/data.md for the independent station, park and channel references.
CHECKS = {
    "2340 C ground": (-157.86081, 21.305666, 2.979 - 0.251 + 0.12),
    "Main basin": (-157.870, 21.306, -40 * 0.3048 - 0.251),
    "Entrance": (-157.871, 21.296, -45 * 0.3048 - 0.251),
    "Diamond Head summit": (-157.81171296, 21.25967593, 760 * 0.3048),
}


def read(path):
    return json.loads(path.read_text(encoding="utf8"))


def verify(dem, a, meta):
    assert a.shape == (4862, 6482)
    assert meta["datum"] == "MSL"
    assert np.isfinite(a).all()
    assert -491 < a.min() < -490 and 958 < a.max() < 959
    for name, (lon, lat, target) in CHECKS.items():
        x, y = (
            round((lon - meta["west"]) / meta["step"]),
            round((meta["north"] - lat) / meta["step"]),
        )
        ref = next(dem.sample([(lon, lat)]))[0]
        assert ref == a[y, x]
        gx, gy = dem.xy(*dem.index(lon, lat))
        error = GEOD.inv(gx, gy, lon, lat)[2]
        assert error < 2.4
        print(
            f"{name:<20} cell center separation {error:.3f} m, elevation {ref:.3f} m MSL, reference {target:.3f} m, difference {ref - target:+.3f} m"
        )
    rows = read(RAW / "features.json")
    assert len(rows) == len({f["id"] for f in rows}) == 36_931
    assert any(
        x["name"] == "Aloha Tower" and x["id"] == "osm:way:61956192" for x in rows
    )
    print(
        "WGS84 ECEF (m) at h=0",
        Transformer.from_crs(4979, 4978, always_xy=True).transform(
            -157.8583, 21.3069, 0
        ),
    )
    print(
        "Honolulu to San Francisco (m)",
        GEOD.inv(-157.8583, 21.3069, -122.4194, 37.7749)[2],
    )


def compare_package(directory, a, meta):
    """Compare package interpolation with withheld original cells, by wet/dry class."""
    groups = [[], []]
    for entry in read(directory / "index.json")["tiles"]:
        with gzip.open(directory / (entry["id"] + ".json.gz")) as f:
            tile = json.load(f)
        if tile["source"] != "dem":
            continue
        b = tile["bounds"]
        k = tile["cells"]
        grid = np.array(tile["heights"], dtype="f8").reshape(k + 1, k + 1)
        step = meta["step"]

        def cells(start, end, step=step):
            return np.arange(
                max(0, int(np.ceil(start / step))), int(np.ceil(end / step)), 13
            )

        x = cells(b["west"] - meta["west"], b["east"] - meta["west"])
        y = cells(meta["north"] - b["north"], meta["north"] - b["south"])
        x = x[x < a.shape[1]]
        y = y[y < a.shape[0]]
        if not len(x) or not len(y):
            continue
        u, v = np.meshgrid(
            (meta["west"] + x * step - b["west"]) * k / (b["east"] - b["west"]),
            (b["north"] - meta["north"] + y * step) * k / (b["north"] - b["south"]),
        )
        i = np.clip(u.astype(int), 0, k - 1)
        j = np.clip(v.astype(int), 0, k - 1)
        du, dv = u - i, v - j
        pred = (grid[j, i] * (1 - du) + grid[j, i + 1] * du) * (1 - dv) + (
            grid[j + 1, i] * (1 - du) + grid[j + 1, i + 1] * du
        ) * dv
        ref = a[np.ix_(y, x)]
        for g, mask in zip(groups, [ref < 0, ref >= 0]):
            g.extend((pred - ref)[mask])
    for name, errors in zip(["seabed", "land"], groups):
        if errors:
            err = np.abs(errors)
            valid = np.isfinite(err)
            print(
                f"{name} sampled {len(err)}, missing {sum(~valid)}, absolute elevation differences (m) p50, p95, max {np.percentile(err[valid], [50, 95, 100])}"
            )


def chart(a, meta):
    import matplotlib

    matplotlib.use("Agg")
    from matplotlib import pyplot as plt
    from matplotlib.colors import LinearSegmentedColormap, TwoSlopeNorm

    colors = [
        "#071E48",
        "#0E5788",
        "#168AAB",
        "#64BAD1",
        "#A6DBE3",
        "#F9DA9E",
        "#92B075",
        "#438174",
        "#225954",
        "#3D4B40",
        "#84725B",
        "#ECE8D6",
    ]
    scale = LinearSegmentedColormap.from_list(
        "coast",
        list(
            zip(
                [0, 0.15, 0.32, 0.45, 0.499999, 0.5, 0.555, 0.65, 0.76, 0.85, 0.94, 1],
                colors,
            )
        ),
        N=4096,
    )
    fig, ax = plt.subplots(figsize=(11, 8))
    step = meta["step"]
    x = meta["west"] + np.arange(0, a.shape[1], 5) * step
    y = meta["north"] - np.arange(0, a.shape[0], 5) * step
    z = a[::5, ::5]
    m = ax.pcolormesh(
        x,
        y,
        z,
        cmap=scale,
        norm=TwoSlopeNorm(vmin=-500, vcenter=0, vmax=960),
        shading="nearest",
    )
    ax.contour(x, y, z, [0], colors="#193650", linewidths=0.45)
    ax.contour(x, y, z, [100, 200, 400, 600, 800], colors="#FFFFFF", linewidths=0.28)
    ax.set_aspect(1 / np.cos(np.deg2rad(21.3)))
    ax.ticklabel_format(useOffset=False)
    ax.set_title("Honolulu terrain and seabed", loc="left", fontsize=16, pad=15)
    ax.set_title(
        "WGS 84     •     Metres above local MSL",
        loc="right",
        fontsize=10,
        pad=15,
    )
    for (name, (lon, lat, _)), offset in zip(
        CHECKS.items(), [(12, -12), (-80, 8), (-76, -10), (10, 2)]
    ):
        ax.scatter([lon], [lat], s=30, c="white", edgecolors="#17283B")
        ax.annotate(
            name,
            (lon, lat),
            xytext=offset,
            textcoords="offset points",
            fontsize=9,
            color="white",
            bbox={
                "boxstyle": "round",
                "facecolor": "#17283B",
                "alpha": 0.93,
                "edgecolor": "none",
            },
        )
    fig.colorbar(m, ax=ax, shrink=0.84, pad=0.03)
    date = read(RAW / "sources.json")[0]["acquired"]
    ax.set_xlabel(
        f"CIRES / NOAA NCEI CUDEM 1/9″ • Honolulu 2021v1 • doi.org/10.25921/ds9v-ky35 • accessed {date} • Simulation only",
        fontsize=9,
        labelpad=14,
    )
    fig.savefig(RAW / "honolulu.png", dpi=135, bbox_inches="tight")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package", type=Path)
    parser.add_argument("--chart", action="store_true")
    args = parser.parse_args()
    meta = read(RAW / "dem.json")
    a = np.memmap(
        RAW / "dem.f32", mode="r", dtype="<f4", shape=(meta["height"], meta["width"])
    )
    with rasterio.open(RAW / "ncei19_n21x50_w158x00_2021v1.tif") as dem:
        verify(dem, a, meta)
    if args.package:
        compare_package(args.package, a, meta)
    if args.chart:
        chart(a, meta)


if __name__ == "__main__":
    main()
