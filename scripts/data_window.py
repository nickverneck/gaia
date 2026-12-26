#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5", "rasterio==1.5.2"]
# ///
"""Fetch a bounded GEBCO or USGS reference crop without merging datums. See docs/data.md."""

import argparse
import hashlib
import json
import math
from datetime import UTC, datetime
from pathlib import Path

import rasterio
from rasterio.windows import Window

GEBCO = "https://zenodo.org/records/15741950/files/gebco_2024_sub_ice_cog.tif"
USGS = "https://prd-tnm.s3.amazonaws.com/StagedProducts/Elevation/13/TIFF/historical/n22w158/USGS_13_n22w158_20250611.tif"
ROOT = Path(__file__).resolve().parents[1] / "raw"


def acquire(provider, west, south, east, north):
    if provider == "usgs":
        if not (
            -158 <= west < east <= -157
            and 21 <= south < north <= 22
            and east - west <= 0.04
            and north - south <= 0.04
        ):
            raise ValueError(
                "Expected NAD83 coordinates in n22w158, at most 0.04° per side."
            )
        url = USGS
        shape, epsg, spacing = (10812, 10812), 4269, 1 / 10800
    elif provider == "gebco":
        if not (
            -180 <= west < east <= 180
            and -90 <= south < north <= 90
            and east - west <= 2
            and north - south <= 2
        ):
            raise ValueError(
                "Expected WGS84 coordinates, at most 2° per side. Split at the antimeridian."
            )
        url = GEBCO
        shape, epsg, spacing = (43200, 86400), 4326, 1 / 240
    else:
        raise ValueError("Unknown provider")
    target = ROOT / provider / f"{west}_{south}_{east}_{north}"
    target.mkdir(parents=True, exist_ok=True)
    tif = target / "subset.tif"
    meta = target / "source.json"
    if (
        tif.exists()
        and meta.exists()
        and hashlib.sha256(tif.read_bytes()).hexdigest()
        == json.loads(meta.read_text())["sha256"]
    ):
        return tif
    print("Estimated 1–5 MiB via HTTP range requests", flush=True)
    with (
        rasterio.Env(GDAL_DISABLE_READDIR_ON_OPEN="EMPTY_DIR", GDAL_HTTP_TIMEOUT="20"),
        rasterio.open("/vsicurl/" + url) as ds,
    ):
        if (
            ds.shape != shape
            or ds.crs.to_epsg() != epsg
            or not all(math.isclose(v, spacing, rel_tol=1e-7) for v in ds.res)
        ):
            raise ValueError("Unexpected source grid")
        extent = ds.window(west, south, east, north)

        def snap(x):
            return round(x, 9)

        left, top = math.floor(snap(extent.col_off)), math.floor(snap(extent.row_off))
        right = math.ceil(snap(extent.col_off + extent.width))
        bottom = math.ceil(snap(extent.row_off + extent.height))
        window = Window(left, top, right - left, bottom - top)
        grid = ds.read(1, window=window)
        with rasterio.open(
            tif,
            "w",
            driver="GTiff",
            count=1,
            crs=ds.crs,
            nodata=ds.nodata,
            width=window.width,
            height=window.height,
            dtype=grid.dtype,
            transform=ds.window_transform(window),
        ) as out:
            out.write(grid, 1)
    info = {
        "id": "gebco",
        "version": "GEBCO 2024 sub-ice, Zenodo 15741950",
        "url": url,
        "coverage": f"W,S,E,N request {west},{south},{east},{north} rounded out to grid",
        "resolution": "15 arcseconds, heterogeneous input accuracy",
        "crs": "WGS 84 geographic",
        "datum": "nominal MSL, heterogeneous vertical sources",
        "acquired": datetime.now(UTC).date().isoformat(),
        "attribution": "GEBCO Compilation Group (2024), GEBCO 2024 Grid, doi:10.5285/1c44ce99-0a0d-5f4f-e063-7086abc0ea0f. Cropped from Stefan Pfenninger's COG, doi:10.5281/zenodo.15741950",
        "license": "GEBCO public domain. COG CC BY 4.0 https://creativecommons.org/licenses/by/4.0/",
        "restrictions": "Credit both sources and indicate changes. No navigation, safety use or implied endorsement.",
        "sha256": hashlib.sha256(tif.read_bytes()).hexdigest(),
    }
    if provider == "usgs":
        info.update(
            id="usgs",
            version="USGS 3DEP 1/3 arcsecond n22w158 20250611",
            crs="NAD83 EPSG:4269",
            datum="NAVD88 per metadata, Hawaii realization unverified",
            resolution="1/3 arcsecond, variable source accuracy",
            attribution="U.S. Geological Survey 3DEP. Native grid cropped by Gaia.",
            license="USGS public data. See " + USGS.replace(".tif", ".xml"),
            restrictions="Credit source, describe changes. No implied endorsement or warranty.",
        )
    meta.write_text(json.dumps(info, indent=2) + "\n")
    return tif


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("provider", choices=["gebco", "usgs"])
    parser.add_argument(
        "--bbox",
        type=float,
        nargs=4,
        metavar=("WEST", "SOUTH", "EAST", "NORTH"),
    )
    args = parser.parse_args()
    example = (
        (-157.95, 21.25, -157.75, 21.40)
        if args.provider == "gebco"
        else (-157.82, 21.255, -157.8, 21.27)
    )
    print(acquire(args.provider, *(args.bbox or example)))
