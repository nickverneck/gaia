#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5","rasterio==1.5.2","pillow==13.0.0","osmium==4.4.0","shapely==2.2.0"]
# ///
"""Stage an isolated 480-tile southeastern Oahu package. Requires the Honolulu inputs."""

import argparse
import hashlib
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import rasterio
from data import DEM, MAP, RAW, Extract, acquired
from PIL import Image
from rasterio.windows import Window
from shapely import box

URL = DEM.replace("w158x00", "w157x75")
HEADER = "2b570a448818a34d16da04695122d4e3f049b5e33daf28043aabb289c5db5dfa"
CHECKSUM = "d222f593971b7aa18a5efc846269ee92a04702426af3042e787162ebd63db42e"


def download(cache, offset, n):
    path = cache / f"east_{offset}.part"
    if not path.is_file() or path.stat().st_size != n:
        subprocess.run(
            [
                "curl",
                "-fsSL",
                "--retry",
                "3",
                "--max-filesize",
                str(n),
                "--range",
                f"{offset}-{offset + n - 1}",
                URL,
                "-o",
                path,
            ],
            check=True,
        )
    return path


def read_east(cache):
    header = download(cache, 0, 65536)
    digest = hashlib.sha256(header.read_bytes())
    if digest.hexdigest() != HEADER:
        raise ValueError("Expected pinned NOAA CUDEM 2021v1 GeoTIFF header")
    # Each selected strip of 16 contiguous TIFF blocks is one HTTP request.
    with Image.open(header) as tif:
        offsets, sizes = tif.tag_v2[324], tif.tag_v2[325]
    paths = [header]
    with tempfile.NamedTemporaryFile(dir=cache) as sparse:
        sparse.write(header.read_bytes())
        for index in range(12 * 32, 32 * 32, 32):
            offset = offsets[index]
            path = download(cache, offset, sum(sizes[index : index + 16]))
            paths.append(path)
            block = path.read_bytes()
            digest.update(block)
            sparse.seek(offset)
            sparse.write(block)
        sparse.flush()
        if digest.hexdigest() != CHECKSUM:
            raise ValueError("Unexpected NOAA range digest, verify source and cache")
        with rasterio.open(sparse.name) as src:
            if src.crs.to_epsg() != 9705 or src.block_shapes != [(256, 256)]:
                raise ValueError("Expected EPSG:9705 tiled raster")
            pixels = src.read(1, window=Window(0, 3245, 3895, 4862), masked=True)
            if pixels.mask.any():
                raise ValueError("Incomplete southeastern Oahu DEM")
            return pixels.data, src.xy(3245, 6), max(map(acquired, paths))


def stage(raw, cache):
    for name in ["city.jsonl", "city-source.json", "NOTICE.txt", "set.json"]:
        shutil.copyfile(RAW / name, raw / name)
    meta = json.loads((RAW / "dem.json").read_text())
    west = np.fromfile(RAW / "dem.f32", dtype="<f4").reshape(
        meta["height"], meta["width"]
    )
    east, origin, date = read_east(cache)
    expected = meta["west"] + (meta["width"] - 1) * meta["step"], meta["north"]
    if west.shape != (4862, 6482) or not np.allclose(
        origin, expected, rtol=0, atol=1e-8
    ):
        raise ValueError("Unexpected western DEM extent")
    # Keep every original sample, including the east halo used for edge interpolation.
    print(
        "Overlap absolute differences in metres (median, P95, max)",
        np.percentile(abs(west[:, -7:] - east[:, :7]), [50, 95, 100]),
    )
    result = np.concatenate((west, east[:, 7:]), axis=1)
    meta["width"] = result.shape[1]
    result.astype("<f4", copy=False).tofile(raw / "dem.f32")
    (raw / "dem.json").write_text(json.dumps(meta))

    sources = json.loads((RAW / "sources.json").read_text())
    dem = next(s for s in sources if s["id"] == "dem")
    source = dem.copy()
    source.update(
        id="dem-east",
        version="NOAA CUDEM n21x50_w157x75 2021v1",
        url=URL,
        acquired=date,
        coverage="Southeast extension W,S,E,N -157.75,21.25,-157.63,21.40",
        ranges_sha256=CHECKSUM,
    )
    del source["sha256"]
    dem["id"] = "dem-west"
    sources.append(source)
    sources.append(
        dict(
            dem,
            id="dem",
            version="CUDEM 2021v1 mosaic dem-west + dem-east",
            coverage="W,S,E,N -157.95,21.25,-157.63,21.40",
            url="https://doi.org/10.25921/ds9v-ky35",
            sha256=hashlib.sha256((raw / "dem.f32").read_bytes()).hexdigest(),
        )
    )
    extract = Extract(bounds=box(-157.95, 21.25, -157.63, 21.4))
    extract.apply_file(str(RAW / MAP.split("/")[-1]), locations=True)
    extract.rows.sort(key=lambda row: row["id"])
    (raw / "features.json").write_text(json.dumps(extract.rows, separators=(",", ":")))
    next(s for s in sources if s["id"] == "features")["coverage"] = (
        "Southeast Oahu W,S,E,N -157.95,21.25,-157.63,21.40"
    )
    (raw / "sources.json").write_text(json.dumps(sources))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    args = parser.parse_args()
    work = args.work.resolve()
    if RAW.parent in (work, *work.parents):
        parser.error("Use a separate staging directory outside Gaia")
    print(
        "44,900,118 additional DEM bytes before cache hits. Allow 500 MB disk for staging and bake.",
        flush=True,
    )
    raw, cache = work / "raw", work / "cache"
    for path in [raw, cache]:
        path.mkdir(parents=True, exist_ok=True)
    stage(raw, cache)


if __name__ == "__main__":
    main()
