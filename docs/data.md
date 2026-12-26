# Honolulu reference data

Simulation only. Do not use these outputs for navigation or safety decisions.

## Acquisition and reproducibility

Reserve 1 GB of disk plus Python dependencies. The cold download is about 176 MiB.
The default preparation uses a single Hawaii topo-bathymetric GeoTIFF and the
Hawaii OSM extract. The scripts use uv with inline dependencies, curl and a
Python version of 3.12 or newer. Python 3.13 was tested.

```sh
uv run scripts/data.py
uv run scripts/data_check.py --chart
# After a Gaia bake
uv run scripts/data_check.py --package assets/world
```

Downloads go to ignored `raw/`, resume via curl, and must match the two SHA-256
digests in the script. Keep original modification times when transferring
the cache. Those dates record the UTC acquisition day in `raw/sources.json`.
A different acquisition day changes provenance. The extraction bounds are
157.95° W to 157.75° W, 21.25° N to 21.40° N. Longitude comes first in array
coordinates. Run the script through completion before baking.

| Local file | Bytes | Purpose |
|---|---:|---|
| ncei19_n21x50_w158x00_2021v1.tif | 158,916,990 | NOAA original |
| hawaii-260101.osm.pbf | 24,749,316 | Geofabrik original |
| dem.f32 | 126,061,936 | North to south rows, west to east columns, little-endian float32 metres |
| dem.json | 126 | Position of first sample center, positive angular step and shape |
| features.json | 12,470,524 | Clipped ways with original IDs, names and height information |
| sources.json | 1,432 | Source and license records |

On 2026-12-26 a repeat extraction using cached source files on a Ryzen 7 2700X
took 25.42 s wall time, 25.22 s user and 0.59 s system time. Linux reported
504,276 KiB peak child RSS. This included uv startup and Python dependency
setup. Cold network duration was not captured. Two independent extractions
produced identical SHA-256 hashes for all four prepared inputs.

## Data provenance and use

- **Terrain and seabed** come from CIRES at the University of Colorado Boulder
  (2014), [CUDEM 1/9 arcsecond, Honolulu subset, NOAA NCEI](https://doi.org/10.25921/ds9v-ky35),
  tile n21x50_w158x00, 2021v1, accessed 2026-12-26.
  [NOAA metadata](https://noaa-nos-coastal-lidar-pds.s3.amazonaws.com/dem/NCEI_ninth_Topobathy_Hawaii_9428/cudem_HI_m9428_met.xml)
  carries use and distribution disclaimers. This public dataset has no accuracy
  warranty. Retain citation, local subset and date. The XML mentions MSL depth,
  but the actual file declares EPSG:9705, WGS 84 plus MSL **height**, and
  labels its grid LMSL. Sample values confirm positive up. No sign change,
  tidal reduction or ellipsoid correction was applied. The integrated grid
  avoids a seam between unrelated land and seabed models. MSL zero-crossings
  approximate a shoreline. Narrow docks, seawalls and tides can disagree
  with map outlines. The 6,482 × 4,862 crop spans −490.752 to 958.456 m with
  zero nodata values. NaN is reserved for missing input. Spacing is about
  3.2 × 3.4 m. Interpolation and differing source surveys limit true detail.
- **Ways** come from © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright)
  via [Geofabrik Hawaii](https://download.geofabrik.de/north-america/us/hawaii.html),
  2026-01-01 snapshot, accessed 2026-12-26. Display attribution and link the
  copyright page for public maps. Distribute adapted databases under
  [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/) and meet its access
  and share-alike obligations when publicly using derived works. These
  obligations are separate from the software license. The input holds 27,961
  closed building outlines, 7,335 road parts, 902 bridge parts, 669 pier parts
  and 64 coastline parts. Geometry is WGS 84 geographic, positional accuracy
  unknown. Only 841 buildings have a parsed explicit height, another 1,568
  carry level tags without parsed heights. Zero indicates unknown height
  during staging. Heights and level-based estimates are relative to local
  ground. No relation assembly, roof modelling or bridge clearance survey is
  implied. Tunnels, invalid ways and non-selected road classes are omitted.
  Multi-part clipping adds a part number to a way ID for the fixed crop.
  In a TerraBake bake only OSM piers and coastlines supplement the adapted
  city features. Retain the additional source credits and notices in that case.

## Checks and interpretation

The check script compares four nearest samples bit-for-bit to Rasterio reads
of the original file. It separately measures horizontal sample-center offset
using pyproj and vertical differences against reference values. Offsets are
quantization distances. These checks do not estimate absolute geolocation or
survey accuracy. The generated chart `raw/honolulu.png` draws every fifth
source sample and labels the control locations.

| Location | Latitude, longitude | Center offset m | CUDEM m MSL | Reference m | Difference m |
|---|---|---:|---:|---:|---:|
| Ground at mark 2340 C | 21.305666, −157.86081 | 0.862 | 2.840 | 2.848 | −0.008 |
| Main basin | 21.306, −157.870 | 1.637 | −12.855 | −12.443 | −0.412 |
| Fort Armstrong entrance | 21.296, −157.871 | 0.468 | −14.981 | −13.967 | −1.014 |
| Diamond Head local maximum | 21.25967593, −157.81171296 | 0.001 | 230.277 | 231.648 | −1.371 |

- [NOAA mark 2340 C](https://api.tidesandcurrents.noaa.gov/mdapi/prod/webapi/stations/1612340/benchmarks.json)
  is 0.12 m below grade. The [station sheet](https://tidesandcurrents.noaa.gov/benchmarks/1612340.html)
  lists 2.979 m above MLLW. At [Honolulu](https://tidesandcurrents.noaa.gov/datums.html?datum=MSL&epoch=0&id=1612340&name=Honolulu&state=HI&units=1)
  MLLW is 0.251 m below MSL. This local adjustment is only used here.
- [USACE harbor project](https://www.poh.usace.army.mil/Missions/Civil-Works/Civil-Works-Projects/Honolulu-Harbor-Modification/)
  design depths of 40 and 45 ft below MLLW provide plausibility checks.
  They cannot establish actual surveyed depths at these samples.
- [Hawaii State Parks brochure](https://www.dlnr.hawaii.gov/dsp/files/2025/08/Diamond-Head-Brochure_5MB.pdf)
  gives approximately 200 ft at the trailhead plus a 560 ft climb. The sample
  position was selected from the local CUDEM peak, so only the elevation
  comparison is independent.

On a 300-tile 64-cell bake the script compared package bilinear interpolation
against every 13th original cell in both axes within each tile. Absolute
differences measure resampling loss, excluding renderer LOD and source error.

| Reference class | Samples | Missing | Median m | P95 m | Maximum m |
|---|---:|---:|---:|---:|---:|
| Below MSL | 49,384 | 0 | 0.029 | 0.253 | 3.615 |
| At or above MSL | 138,116 | 0 | 0.155 | 1.283 | 18.786 |

## Optional reference grids

Each command uses HTTP range reads and saves a small GeoTIFF plus metadata
under `raw/<provider>/`. Estimate 1–5 MiB network per example. Neither
source is merged into CUDEM. Each provider accepts an optional
`--bbox WEST SOUTH EAST NORTH` in its native CRS, rounded outward to cells.
Split requests at the antimeridian.

```sh
uv run scripts/data_window.py gebco
uv run scripts/data_window.py usgs
```

- [GEBCO Compilation Group 2024 grid](https://doi.org/10.5285/1c44ce99-0a0d-5f4f-e063-7086abc0ea0f),
  sub-ice model, public domain with [conditions](https://www.gebco.net/data-products/gridded-bathymetry/terms-of-use).
  This crop uses [Stefan Pfenninger's cloud-optimized GeoTIFF](https://zenodo.org/records/15741950),
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Attribute both,
  indicate the crop, avoid implied endorsement and exclude navigation and
  safety use. The 2026-12-26 Honolulu window contains 48 × 36 samples, −477 to
  823 m, 3,841 bytes, WGS 84, 15 arcseconds, nominal MSL with mixed input
  datums. Maximum request 2° per axis. Accuracy varies.
- [USGS 3DEP n22w158 2025-06-11 metadata](https://prd-tnm.s3.amazonaws.com/StagedProducts/Elevation/13/TIFF/historical/n22w158/USGS_13_n22w158_20250611.xml).
  Public USGS data, no warranty. Credit USGS, identify cropping and avoid
  implied endorsement. Diamond Head test window acquired 2026-12-26, 217 × 163
  samples, maximum 228.949 m at 1/3 arcsecond. NAD83 geographic coordinates.
  Metadata lists NAVD88. The Hawaiian vertical realization was not verified,
  so do not treat these heights as local MSL. Requests are limited to the
  n22w158 tile and 0.04° per axis. Source surveys can overlap NOAA inputs.
