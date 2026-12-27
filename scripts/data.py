#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5","osmium==4.4.0","rasterio==1.5.2","shapely==2.2.0"]
# ///
"""Acquire the Honolulu reference inputs. See docs/data.md for terms and estimates."""

import json
import re
import subprocess
import time
from collections import Counter
from datetime import UTC, datetime
from hashlib import file_digest
from pathlib import Path

import numpy as np
import osmium
import rasterio
from rasterio.windows import Window
from shapely import LineString, Polygon, box, get_parts

RAW = Path(__file__).resolve().parents[1] / "raw"
WEST, SOUTH, EAST, NORTH = -157.95, 21.25, -157.75, 21.40
BOUNDS = box(WEST, SOUTH, EAST, NORTH)
DEM = "https://noaa-nos-coastal-lidar-pds.s3.amazonaws.com/dem/NCEI_ninth_Topobathy_Hawaii_9428/tiles/ncei19_n21x50_w158x00_2021v1.tif"
MAP = "https://download.geofabrik.de/north-america/us/hawaii/hawaii-260101.osm.pbf"
DIGEST = {
    DEM: "8bc1bfe474516f171fcbad087b6711e0d9497e5f13157f05a05113a511c8d28e",
    MAP: "722fb4e05c09247e4cb3d2f40eeb518c9e7565055e209eba8cd220b70ced5457",
}


def download(url):
    path = RAW / url.rsplit("/", 1)[-1]
    partial = path.with_suffix(path.suffix + ".partial")
    if not path.exists():
        start = time.monotonic()
        subprocess.run(
            [
                "curl",
                "-fLS",
                "--retry",
                "3",
                "-C",
                "-",
                "--max-filesize",
                "200M",
                "-o",
                partial,
                url,
            ],
            check=True,
        )
        print(f"Downloaded {path.name} in {time.monotonic() - start:.2f} s")
    with (path if path.exists() else partial).open("rb") as stream:
        if file_digest(stream, "sha256").hexdigest() != DIGEST[url]:
            raise ValueError(
                f"Unexpected SHA256, check upstream before deleting {stream.name}"
            )
    if not path.exists():
        partial.replace(path)
    return path


def write(name, data):
    (RAW / name).write_text(
        json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":"))
        + "\n",
        encoding="utf8",
    )


def crop(path):
    with rasterio.open(path) as ds:
        if ds.crs.to_epsg() != 9705 or not np.isclose(ds.res, 1 / 32400).all():
            raise ValueError("Expected WGS 84 + MSL height at 1/9 arcsecond")
        top, left = ds.index(WEST, NORTH)
        bottom, right = ds.index(EAST, SOUTH)
        w = Window(left, top, right - left + 1, bottom - top + 1)
        grid = ds.read(1, window=w, masked=True).filled(np.nan)
        west, north = ds.xy(top, left)
        grid.astype("<f4", copy=False).tofile(RAW / "dem.f32")
        write(
            "dem.json",
            {
                "width": w.width,
                "height": w.height,
                "west": west,
                "north": north,
                "step": ds.res[0],
                "datum": "MSL",
            },
        )
        print(
            grid.shape,
            "range (m)",
            np.nanmin(grid),
            np.nanmax(grid),
            "missing",
            np.isnan(grid).sum(),
        )


def height(tags):
    text = tags.get("height", "").strip()
    match = re.fullmatch(r"([0-9]+(?:\.[0-9]+)?)\s*(ft|m|')?", text)
    if match:
        scale = 0.3048 if match[2] in ("ft", "'") else 1
        return float(match[1]) * scale, text
    return 0, text


def classify(tags):
    if tags.get("natural") == "coastline":
        return "coastline"
    if tags.get("man_made") == "pier":
        return "pier"
    if tags.get("building") not in (None, "no"):
        return "building"
    road = tags.get("highway")
    if road and tags.get("tunnel") not in (None, "no"):
        return None
    if road and tags.get("bridge") not in (None, "no"):
        return "bridge"
    if road in {
        "motorway",
        "trunk",
        "primary",
        "secondary",
        "tertiary",
        "motorway_link",
        "trunk_link",
        "primary_link",
        "secondary_link",
        "tertiary_link",
        "residential",
        "unclassified",
    }:
        return "road"
    return None


class Extract(osmium.SimpleHandler):
    def __init__(self, bounds=BOUNDS):
        super().__init__()
        self.bounds = bounds
        self.rows = []

    def way(self, way):
        tags = way.tags
        kind = classify(tags)
        if (
            not kind
            or len(way.nodes) < 2
            or not all(n.location.valid() for n in way.nodes)
        ):
            return
        points = [(n.lon, n.lat) for n in way.nodes]
        area = kind in ("building", "pier") and way.is_closed() and len(points) >= 4
        if kind == "building" and not area:
            return
        geom = Polygon(points) if area else LineString(points)
        if not geom.is_valid or not geom.intersects(self.bounds):
            return
        parts = (
            [geom]
            if self.bounds.covers(geom)
            else get_parts(geom.intersection(self.bounds))
        )
        for i, part in enumerate(parts):
            if part.is_empty or part.geom_type != geom.geom_type:
                continue
            points = list(part.exterior.coords if area else part.coords)
            ident = f"osm:way:{way.id}" + (f":part{i}" if len(parts) > 1 else "")
            meters, raw = height(tags)
            self.rows.append(
                {
                    "id": ident,
                    "kind": kind,
                    "points": points,
                    "height": meters,
                    "name": tags.get("name", ""),
                    "levels": tags.get("building:levels", ""),
                    "height_tag": raw,
                    "highway": tags.get("highway", ""),
                }
            )


def acquired(path):
    return datetime.fromtimestamp(path.stat().st_mtime, UTC).date().isoformat()


def main():
    print("Cold cache estimate: ~176 MB download, reserve 1 GB disk.", flush=True)
    RAW.mkdir(exist_ok=True)
    dem, osm = download(DEM), download(MAP)
    crop(dem)
    extract = Extract()
    extract.apply_file(str(osm), locations=True)
    extract.rows.sort(key=lambda f: f["id"])
    print(Counter(f["kind"] for f in extract.rows))
    write("features.json", extract.rows)
    common = {
        "coverage": f"Honolulu subset W,S,E,N {WEST},{SOUTH},{EAST},{NORTH}",
        "crs": "EPSG:4326",
    }
    write(
        "sources.json",
        [
            dict(
                **common,
                id="dem",
                version="NOAA CUDEM n21x50_w158x00 2021v1",
                url=DEM,
                acquired=acquired(dem),
                datum="MSL",
                sha256=DIGEST[DEM],
                resolution="1/9 arcsecond grid (~3.2 x 3.4 m), variable accuracy",
                license="NOAA public data, see https://doi.org/10.25921/ds9v-ky35",
                attribution="CIRES, University of Colorado Boulder (2014), CUDEM 1/9 arcsecond, Honolulu subset, NOAA NCEI. https://doi.org/10.25921/ds9v-ky35",
                restrictions="Not for navigation. No warranty. Cite dataset, subset and access date.",
            ),
            dict(
                **common,
                id="features",
                version="Geofabrik Hawaii 2026-01-01",
                url=MAP,
                acquired=acquired(osm),
                datum="heights relative to ground where mapped",
                resolution="variable, no uniform accuracy",
                sha256=DIGEST[MAP],
                license="ODbL 1.0 https://opendatacommons.org/licenses/odbl/1-0/",
                attribution="© OpenStreetMap contributors https://www.openstreetmap.org/copyright via Geofabrik",
                restrictions="Attribute publicly and share derivative databases on ODbL terms.",
            ),
        ],
    )


if __name__ == "__main__":
    main()
