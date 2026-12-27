# Honolulu orthophotos

Credit **USDA-FSA Aerial Photography Field Office**, via NOAA Office for Coastal Management. [NOAA InPort 69406](https://www.fisheries.noaa.gov/inport/item/69406) records no access or use constraints and requests credit for derivatives. The source imagery is NAIP RGB plus near infrared. [Digital Coast dataset 9668](https://coastalimagery.blob.core.windows.net/digitalcoast/HI_NAIP_2021_9668/index.html) covers Hawaii. We use only twelve quarter quadrangles with dates 2022-01-27, 2022-12-15 and 2023-01-18 in their filenames. Each file can contain more than one flight line. Exact per-pixel dates and absolute positional errors are unknown. For simulation only. See [NOAA CUDEM and urban feature credits](data.md) for the separate terrain and city inputs.

Run after the full Honolulu bake. The terrain package supplies the shoreline mask. This stage does not rewrite heights or features.

```sh
uv run scripts/imagery.py
uv run scripts/imagery.py --check
# Optional native BC1 / DXT1 texture mip chains
uv run scripts/bc1.py
```

The compiler requests 79,853,101 bytes in total from NOAA before cache hits. Each HTTP range ends at the last block of the 8× overview and includes headers and smaller overviews. Downloading the full 0.6 m rasters would exceed 4 GB. SHA-256 pins the selected prefixes. Incomplete files cannot enter the cache. The acquisition date records the last cache file's UTC modification date (2026-12-27 on this run). Preserve timestamps when moving the cache. The script writes `assets/world/imagery/source.json` and registers the layer in the world index after successful encoding. Pass `--world DIR` for another full Honolulu package, `--cache DIR` for a separate cache. Rebake imagery and any BC1 copies after rebuilding the base terrain.

## Geometry and filtering

- Rasterio reprojects the approximately 4.8 m NAD83 UTM zone 4N overviews (EPSG:26904) to a north-up WGS84 (EPSG:4326) grid with bilinear sampling. Later files in the manifest win overlaps. The 20 × 15 crop spans 157.95–157.75° W and 21.25–21.40° N.
- Each 0.01° tile uses 256² texels, about 4.05 × 4.33 m spacing. Upsampling adds no measured detail. Two neighboring texels on each side give a 260² JPEG. Map the west-to-east and north-to-south fractions through `(2 + 256 * fraction) / 260`. Optional BC1 resizes the entire padded image, preserving these normalized coordinates. Its nine mip levels require 43,704 payload bytes per tile, excluding 128-byte DDS headers. BC1 saves GPU memory but increases transfer volume compared with JPEG.
- Terrain at or below local MSL receives a neutral sand color before encoding. The photograph fades in over 0 to +0.5 m. Masking uses the canonical full terrain grid at texel centers, including neighboring tiles. Physical water state is independent. This approximation cannot remove every discrepancy from tides, terrain simplification, image age or texture filtering. Sand color does not imply a seabed classification. Rooftop images, camera parallax, shadows and clouds can remain visible around procedural buildings.
- Each `.ndvi.raw` contains 64 × 64 north-up bytes with no border. The index is (near infrared − red) / (near infrared + red), calculated from 4 × 4 means before water masking or JPEG encoding. Decode nonzero bytes with `(byte - 128) / 127` in floating point. Zero is reserved for missing observations. This is a greenness proxy from color-balanced digital numbers. It cannot establish species, canopy height or the location of a particular tree.

## Reproduction checks

Two 64-cell cached runs took 7.71 and 7.53 s with peak RSS of 301,392 and 301,592 KiB. All 300 JPEGs (6,219,644 bytes), 300 greenness grids (1,228,800 bytes), source record and index matched byte-for-byte. Repeat with `python3 scripts/terra-time.py uv run scripts/imagery.py`. Acquisition on another date can change metadata.

The offline `--check` reads all 565 neighboring four-pixel overlaps. Mean absolute channel discrepancy was 1.646 on a 0–255 scale, with 3.453 on the worst edge. JPEG compression is lossy. A cross-layer check compares the dark central opening of the Hawaii State Capitol roof to the projected center of the Overture courtyard ring. The centers differed by 1.975 pixels (roughly 8 m). This checks orientation and coarse alignment at one recognizable landmark. Roof displacement, illumination and footprint errors all contribute. It is insufficient to establish survey accuracy.
