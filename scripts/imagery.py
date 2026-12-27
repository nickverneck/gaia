#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.5.5","rasterio==1.5.2","pillow==13.0.0"]
# ///
"""Compile the fixed Honolulu NAIP crop using only the GeoTIFF overview ranges."""

import argparse
import gzip
import json
import subprocess
from datetime import UTC, datetime
from hashlib import file_digest
from pathlib import Path

import numpy as np
import rasterio
from PIL import Image
from rasterio.transform import from_origin
from rasterio.warp import Resampling, reproject

ROOT = Path(__file__).resolve().parents[1]
BASE = "https://coastalimagery.blob.core.windows.net/digitalcoast/HI_NAIP_2021_9668/"
# Prefix through the last 8x overview block. Full resolution would need >4 GB.
PREFIXES = {
    "m_2115733_se_04_060_20221215.tif": (
        8_066_558,
        "ab9ec3b409cdbe373767c2686f4dcce3a533d73b4f2727d9e42f56a616a9991f",
    ),
    "m_2115733_sw_04_060_20221215.tif": (
        7_943_289,
        "7f91b07ee881cb183cf3c0ebac873101a0e19d49b7473bbd657c6e650fc9f562",
    ),
    "m_2115734_se_04_060_20221215.tif": (
        7_517_606,
        "667249be039ee72c7f2c0a1404d18631634841632f333642f2b1dbf892f8139a",
    ),
    "m_2115734_sw_04_060_20230118.tif": (
        7_862_783,
        "1b22b9c0b3ff1cff170e456b1a08924a43f94430cb435290ee061ad15c8318a8",
    ),
    "m_2115741_ne_04_060_20221215.tif": (
        8_118_398,
        "049e20c1048b478c9f95d86ebde754e6e1b854f9b50b8e07413d9c1ae8a192f8",
    ),
    "m_2115741_nw_04_060_20221215.tif": (
        6_723_103,
        "e834946786855f4bd551d92ad1c4dcb6cc9c63d873fa7a1b4fdce2f31798469d",
    ),
    "m_2115741_se_04_060_20220127.tif": (
        2_441_006,
        "9d34744c13dc93f07697188231aa777cde21d8e1df06bae35971ff96009407fa",
    ),
    "m_2115741_sw_04_060_20220127.tif": (
        1_753_354,
        "0a91cae9d299779254fcd378d4fc781599cbeefff7c651957d06ef989b98b8ba",
    ),
    "m_2115742_ne_04_060_20221215.tif": (
        7_881_706,
        "504a28fa34751cba86b35d9a6581e89368c06c8f24534bfc918c1399e3b67b7e",
    ),
    "m_2115742_nw_04_060_20221215.tif": (
        8_280_227,
        "baacf535b40aa4b653101f9c5ce9f33eb2c0678999db46887ca7b47bd541da9a",
    ),
    "m_2115742_se_04_060_20220127.tif": (
        7_445_308,
        "0cdeb4b0d574e5c12a645829ed256b8cb2e476f234b69c049c4d9018bde3cfd7",
    ),
    "m_2115742_sw_04_060_20220127.tif": (
        5_819_763,
        "03fd7e8c26426ae109b65c4cc52f1fbfbcc8b2493fe0c460d39c630aabeede7c",
    ),
}
EAST_PREFIXES = {
    "m_2115735_se_04_060_20221215.tif": (
        1761295,
        "b3d7835c6fcd34d1bdccbc742cf8e6b49d63158effe1bfa78c24a0b9d08e98b7",
    ),
    "m_2115735_sw_04_060_20221215.tif": (
        5217629,
        "c6bd1d5ab2d85d5cedea306bdcbb4c48923a52a5e92fe47def204435a6ba83a6",
    ),
    "m_2115743_ne_04_060_20221215.tif": (
        3354099,
        "c69080588066e7ac4e7977c6446b471de6d9f04b1160d6603bf83d6ac50f2994",
    ),
    "m_2115743_nw_04_060_20221215.tif": (
        7339144,
        "8c4e42b6946f3230c815886d329c9802473dff6ecf96df83f9a3918b0bb33326",
    ),
    "m_2115743_se_04_060_20221129.tif": (
        4329504,
        "91e7454d31fb3ed31479f70c33b7b2ab479c527949e2d44b568b82c044eeb144",
    ),
    "m_2115743_sw_04_060_20221129.tif": (
        6495973,
        "259595793af295e1a623e941a8603513dc92aa3965c0357a62d9410541866871",
    ),
}
PIXELS, BORDER = 256, 2
WEST, NORTH = -15795, 2140  # centidegrees
SIZE = 20, 15
STEP = 1 / (PIXELS * 100)
TRANSFORM = from_origin(
    WEST / 100 - BORDER * STEP, NORTH / 100 + BORDER * STEP, STEP, STEP
)


def acquire(cache, name):
    size, digest = PREFIXES[name]
    target = cache / (name + ".prefix")
    partial = target.with_suffix(".part")
    path = target if target.exists() else partial
    if path == partial:
        subprocess.run(
            [
                "curl",
                "-fsSL",
                "--retry",
                "3",
                "--range",
                f"0-{size - 1}",
                "--max-filesize",
                str(size),
                "-o",
                partial,
                BASE + name,
            ],
            check=True,
        )
    with path.open("rb") as handle:
        if (
            path.stat().st_size != size
            or file_digest(handle, "sha256").hexdigest() != digest
        ):
            raise ValueError(f"Unexpected bytes in {path}, check NOAA upstream")
    if path == partial:
        partial.replace(target)
    return target


def mosaic(paths):
    w, h = SIZE
    out = np.zeros(
        (4, PIXELS * h + 2 * BORDER, PIXELS * w + 2 * BORDER), dtype=np.uint8
    )
    for path in paths:
        with rasterio.open(path, overview_level=2) as src:
            if (
                src.crs.to_epsg() != 26904
                or src.count != 4
                or not np.allclose(src.res, 4.8, atol=0.01)
            ):
                raise ValueError(
                    f"Expected NAD83 UTM zone 4N RGB+IR overview in {path}"
                )
            reproject(
                src.read(),
                out,
                src_transform=src.transform,
                src_crs=src.crs,
                src_nodata=0,
                dst_transform=TRANSFORM,
                dst_crs="EPSG:4326",
                init_dest_nodata=False,
                resampling=Resampling.bilinear,
            )
    if not out.all():
        raise ValueError(
            "Missing coverage or unexpected zero band in Honolulu NAIP mosaic"
        )
    return out


def vegetation(tile):
    # Ratio after averaging 4×4 blocks on the unpadded tile, never from lossy JPEG.
    core = tile[:, BORDER:-BORDER, BORDER:-BORDER]
    red, nir = core[[0, 3]].reshape(2, 64, 4, 64, 4).mean((2, 4))
    return np.rint(128 + 127 * (nir - red) / (nir + red)).astype(np.uint8)


def heights(world):
    index = json.loads((world / "index.json").read_text())
    dem = next(s for s in index["sources"] if s["id"] == "dem")
    if dem["datum"] != "MSL":
        raise ValueError("Coastal masking requires local MSL heights")
    w, h = SIZE
    grid = None
    for row in range(h):
        for col in range(w):
            west, north = WEST + col, NORTH - row
            with gzip.open(world / f"d100_{west}_{north - 1}.json.gz") as stream:
                data = json.load(stream)
            b = data["bounds"]
            if any(
                abs(b[key] * 100 - value) > 1e-8
                for key, value in (
                    ("west", west),
                    ("east", west + 1),
                    ("north", north),
                    ("south", north - 1),
                )
            ):
                raise ValueError("Unexpected Honolulu tile extent")
            n = data["cells"]
            if grid is None:
                grid = np.full((n * h + 1, n * w + 1), np.nan, dtype=np.float32)
            if grid.shape != (n * h + 1, n * w + 1):
                raise ValueError("Mixed terrain grid resolution")
            block = grid[row * n : row * n + n + 1, col * n : col * n + n + 1]
            values = np.array(data["heights"], dtype=np.float32).reshape(block.shape)
            if not np.isfinite(values).all() or np.any(
                np.isfinite(block) & (block != values)
            ):
                raise ValueError(
                    "Missing heights or inconsistent shared terrain samples"
                )
            block[:] = values
    return grid


def mask(tile, grid, col, row):
    # Sample the canonical grid at texel centers, including neighboring tiles in the gutter.
    def axis(offset, last, count):
        pixels = np.arange(-BORDER, PIXELS + BORDER) + 0.5
        p = np.clip((offset + pixels / PIXELS) * (last // count), 0, last)
        i = np.minimum(p.astype(int), last - 1)
        return i, p - i

    x, u = axis(col, grid.shape[1] - 1, SIZE[0])
    y, v = axis(row, grid.shape[0] - 1, SIZE[1])

    def scanline(j):
        return grid[j[:, None], x] * (1 - u) + grid[j[:, None], x + 1] * u

    h = scanline(y) * (1 - v[:, None]) + scanline(y + 1) * v[:, None]
    blend = np.clip(h / 0.5, 0, 1)[..., None]
    rgb = np.moveaxis(tile[:3], 0, -1)
    return np.rint(rgb * blend + (160, 147, 118) * (1 - blend)).astype(np.uint8)


def compile_tiles(out, grid, dest):
    w, h = SIZE
    rgb_bytes = ndvi_bytes = 0
    for row in range(h):
        for col in range(w):
            x, y = PIXELS * col, PIXELS * row
            tile_id = f"d100_{WEST + col}_{NORTH - 1 - row}"
            edge = PIXELS + 2 * BORDER
            tile = out[:, y : y + edge, x : x + edge]
            jpg = dest / (tile_id + ".jpg")
            ndvi = dest / (tile_id + ".ndvi.raw")
            Image.fromarray(mask(tile, grid, col, row)).save(
                jpg, quality=90, subsampling=0
            )
            vegetation(tile).tofile(ndvi)
            rgb_bytes += jpg.stat().st_size
            ndvi_bytes += ndvi.stat().st_size
    print(f"{w * h} tiles, {rgb_bytes:,} JPEG bytes, {ndvi_bytes:,} NDVI bytes")


def check(world):
    dest = world / "imagery"
    source = json.loads((dest / "source.json").read_text())
    sources = json.loads((world / "index.json").read_text())["sources"]
    matches = [s for s in sources if s["id"] == "naip"]
    if len(matches) != 1 or not source.items() <= matches[0].items():
        raise ValueError("NAIP source missing or stale in index")
    errors, north = [], {}
    for row in range(SIZE[1]):
        west = None
        for col in range(SIZE[0]):
            name = f"d100_{WEST + col}_{NORTH - 1 - row}"
            tile = np.asarray(Image.open(dest / (name + ".jpg")), dtype=np.int16)
            ndvi = np.fromfile(dest / (name + ".ndvi.raw"), dtype=np.uint8)
            if tile.shape != (260, 260, 3) or len(ndvi) != 4096 or not ndvi.all():
                raise ValueError(f"Unexpected image shape or missing NDVI in {name}")
            if west is not None:
                errors.append(np.abs(tile[:, :4] - west).mean())
            if row:
                errors.append(np.abs(tile[:4] - north[col]).mean())
            north[col] = tile[-4:].copy()
            west = tile[:, -4:].copy()
    print(
        f"{len(errors)} shared edges, RGB overlap MAE {np.mean(errors):.3f}, worst edge {max(errors):.3f}"
    )
    if max(errors) > 5:
        raise ValueError("Unexpected discontinuity at tile boundary")

    # The dark central opening in the Hawaii State Capitol roof tests orientation and placement.
    name = "d100_-15786_2130"
    with gzip.open(world / (name + ".json.gz")) as stream:
        features = json.load(stream)["features"]
    capitol = next(
        f
        for f in features
        if f["id"] == "overture:388e4fee-507c-479c-9f98-6f8dae52b54a"
    )
    ring = capitol["path"][capitol["holes"][0] :]
    pos = np.mean([[p["lon"], p["lat"]] for p in ring], axis=0)
    predicted = BORDER + (pos - [-157.86, 21.31]) * [25600, -25600]
    rgb = np.asarray(Image.open(dest / (name + ".jpg")))
    y, x = np.where(rgb[64:76, 65:77].mean(axis=2) < 100)
    if not 10 <= len(x) <= 40:
        raise ValueError("Expected Capitol roof opening")
    observed = np.array([x.mean() + 65.5, y.mean() + 64.5])
    error = np.linalg.norm(predicted - observed)
    print(
        f"Capitol opening {predicted} projected, {observed} observed, {error:.3f} px apart"
    )
    if error > 3:
        raise ValueError("Capitol alignment regression")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--cache", type=Path, default=ROOT / "raw" / "naip")
    p.add_argument("--world", type=Path, default=ROOT / "assets" / "world")
    p.add_argument(
        "--check",
        action="store_true",
        help="Validate an existing TerraBake Honolulu world",
    )
    p.add_argument(
        "--southeast",
        action="store_true",
        help="Include the staged eastern coastal extension",
    )
    args = p.parse_args()
    global SIZE
    if args.southeast:
        SIZE = 32, 15
        PREFIXES.update(EAST_PREFIXES)
    if args.check:
        check(args.world)
        return
    print(
        f"NOAA Digital Coast 9668, {sum(n for n, _ in PREFIXES.values()):,} source bytes before cache hits",
        flush=True,
    )
    dest = args.world / "imagery"
    grid = heights(args.world)
    args.cache.mkdir(parents=True, exist_ok=True)
    paths = [acquire(args.cache, name) for name in PREFIXES]
    acquired = datetime.fromtimestamp(max(p.stat().st_mtime for p in paths), UTC).date()
    dest.mkdir(parents=True, exist_ok=True)
    compile_tiles(mosaic(paths), grid, dest)
    source = {
        "id": "naip",
        "version": "Hawaii NAIP 9668, quarter-quads dated 2022-01-27, 2022-12-15 and 2023-01-18",
        "acquired": acquired.isoformat(),
        "license": "No access or use constraints per NOAA InPort 69406",
        "attribution": "USDA-FSA Aerial Photography Field Office, via NOAA Office for Coastal Management",
        "restrictions": "Credit requested. No warranty. Unsuitable for legally binding applications.",
        "coverage": "Honolulu W,S,E,N -157.95,21.25,-157.75,21.40",
        "resolution": "0.60 m source via ~4.8 m overviews. RGB 256² and NDVI proxy 64² per 0.01°",
        "crs": "EPSG:26904 to EPSG:4326",
        "datum": "NAD83 to WGS84, no heights",
        "url": "https://www.fisheries.noaa.gov/inport/item/69406",
    }
    if args.southeast:
        source["version"] += ", also 2022-11-29"
        source["coverage"] = "Southeast Oahu W,S,E,N -157.95,21.25,-157.63,21.40"
    (dest / "source.json").write_text(
        json.dumps(source, indent=2, ensure_ascii=False) + "\n"
    )

    index = args.world / "index.json"
    data = json.loads(index.read_text())
    data["sources"] = [s for s in data["sources"] if s["id"] != "naip"] + [source]
    tmp = index.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False, separators=(",", ":")))
    tmp.replace(index)


if __name__ == "__main__":
    main()
