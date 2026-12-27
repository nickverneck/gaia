# TerraBake on Linux

Resource estimate before acquisition, 26 Dec 2026. For Honolulu centered at
21.292° N, 157.837° W (12 × 8 km), upstream fetch --size-only reported
63,650,843 compressed bytes across 14 Overture row groups, plus HTTP metadata
and retries. Allow another 100 MB for Mapterhorn XYZ WebP and coverage requests
and 1 GB temporary scratch for this area. Upstream estimates 410 MB peak RAM
for the city bake. Do not scale this to the island without a new estimate.

## Reproduction

On x86-64 Arch use Rust 1.100.1, a C toolchain, OpenSSL, pkg-config,
Python 3, Git, tar and curl. The research checkout lives alongside the Rust
directory at [TerraBake revision 1be785c9e9574dfe16b81ecef32e993bd97d7f7a](https://github.com/OldSlash/TerraBake/tree/1be785c9e9574dfe16b81ecef32e993bd97d7f7a).
The script initializes the checkout if missing, verifies the commit and
tracked files and fetches [DuckDB 2.0.1](https://github.com/duckdb/duckdb/releases/tag/v2.0.1)
for glibc Linux (28,207,066-byte archive verified by SHA-256). No global
installation is needed. Allow several GB for compiler targets. Use an absolute
build directory on a volume with space. These commands run from Gaia.

```bash
export TERRA_TARGET=/mnt/games/gaia-build/terra
export TERRABAKE_DIR="$(realpath -m ../../gaia-research/TerraBake)"
scripts/terrabake.sh estimate
scripts/terrabake.sh bake
setdir="$TERRABAKE_DIR/data/baked/honolulu"
mkdir -p raw
CARGO_TARGET_DIR="$TERRA_TARGET" cargo run --locked --manifest-path tools/import/Cargo.toml -- "$setdir" 2026-12-26
scripts/terra-check.py
scripts/terrabake.sh test
scripts/terra-wasi.sh
```

For city features alone, use `scripts/terrabake.sh city` in place of bake.
Replace the date argument with the actual date of the original download.
The importer expects the default checkout path. Preserve data/raw/honolulu
and its hashed manifests. Overture releases rotate and Mapterhorn is a live
endpoint. Use `scripts/terrabake.sh offline` to rebake from those inputs
once the toolchain and dependencies are cached. The script checks the
100 MB Overture row group budget before starting the full download.
This check excludes metadata, elevation requests and retries.

The test command uses a disposable copy of the upstream tree for two
OS-specific test strings. The WASI command uses Clang, llvm-ar and Node
26, downloads checksum-checked WASI standard library and libc headers to
the build volume and runs upstream's browser host tests.

### Repeatability and benchmarks

```bash
CARGO_TARGET_DIR="$TERRA_TARGET" cargo build --locked --manifest-path tools/import/Cargo.toml --example decode
python3 scripts/terra-time.py "$TERRA_TARGET/debug/examples/decode" "$setdir/tiles"
export LD_LIBRARY_PATH="$TERRABAKE_DIR/.tools/duckdb"
timer="$PWD/scripts/terra-time.py"
areas="$PWD/scripts/terra-areas"
cd "$TERRABAKE_DIR"
tool="$TERRA_TARGET/debug/terrabake"
python3 "$timer" "$tool" bake honolulu --areas-dir "$areas" --release 2026-12-16.0 --ids --baked-dir data/recheck
python3 "$timer" "$tool" bake-terrain honolulu --areas-dir "$areas" --baked-dir data/recheck
diff -rq data/{baked,recheck}/honolulu/tiles
python3 "$timer" "$tool-glb" "$setdir/tiles/-3_1.city.parquet" --threads 1 -o data/downtown.glb
python3 "$timer" "$tool-glb" "$setdir/tiles/-3_1.city.parquet" --threads 1 --small -o data/downtown-small.glb
```

Measurements on 26 December 2026 on a Ryzen 7 2700X, 32 GiB, Arch
Linux, Rust dev profile with debug info off. These are single process
measurements from Python resource.getrusage on a shared system with
concurrent compilation. City and terrain downloads overlapped. First
fetches followed the size probe, which already cached footers. Warm bakes
used the same raw inputs and a fresh output directory. OS page caches
were left alone. CPU percentage is relative to one logical core.

| Task | Wall seconds | Peak RSS KiB | CPU % | Tiles/s |
|---|---:|---:|---:|---:|
| Overture fetch | 17.477 | 326172 | 37.79 | — |
| Mapterhorn fetch | 5.333 | 65044 | 24.04 | — |
| Cached Overture fetch | 0.405 | 57200 | 99.27 | — |
| Cached Mapterhorn fetch | 0.553 | 56872 | 99.27 | — |
| City first bake | 24.128 | 150104 | 156.14 | 3.98 |
| City repeat | 20.187 | 148512 | 169.69 | 4.76 |
| Terrain first bake | 114.690 | 145776 | 94.84 | 0.84 |
| Terrain repeat | 93.408 | 145892 | 98.04 | 1.03 |

All 384 tile and sidecar files matched byte-for-byte between bakes.
Timing reports vary. Sorted by filename, concatenated city tile SHA-256
was `aa29441f02ba2d6a441c887a8c725070e65838dcff2c4bbf6d9f776190e429a7`.
Terrain was `f8df1f54731121261b424dcdd9ce73e910eb30106dd76048585474d8fd796f14`.

The 96 tiles span 21.25586–21.32813° N and 157.89484–157.77916° W
(enclosing box). City Parquet occupies 3,174,650 bytes, including 1,435,399
header bytes. Raw column bytes / stored column bytes equal
5,130,412 / 1,739,251 = 2.95. Terrain occupies 1,974,635 bytes, source
sidecars 276,512 and IDs 2,943,880. The set with notices and reports
occupied 8,476,920 bytes. The default rules emitted 58,589 rows including
28,384 buildings, 17,808 road/rail segments and 1,424 water polygons.
A 3 km network margin widens the Overture fetch beyond the baked area.

The decoder example does one warmup and five timed passes per mask, 480
file reads per case. Wall time includes opening, validating and decoding
each file. Peak RSS was 14,472 KiB for the process.

| Selection | Rows/pass | Median ms | P95 ms | P99 ms | Sum ms |
|---|---:|---:|---:|---:|---:|
| All city layers | 58589 | 15.721 | 38.461 | 47.564 | 8178.105 |
| Buildings | 28384 | 5.576 | 19.222 | 27.391 | 3367.689 |

The single-thread GLB export for downtown tile (-3,1) used 45,898 bytes
of city and 20,477 of terrain. Default output contained 41,775 triangles
in 962,232 bytes and took 1.726 s, 21,264 KiB peak. Quantized output
contained 41,626 triangles in 791,052 bytes and took 1.549 s, 21,196 KiB.
The exporter embeds source files by default. It draws water. Avoid using it
directly as an Okeanous scene. These timings measure offline preparation.

### Validation

The independent Python check uses pyproj 3.8.0 with PROJ 9.8.1 to
project the Gaia importer’s WGS84 output back into TerraBake's system.
It matches source IDs and exterior vertex order to the upstream CLI's
canonical dumps. Across 28,384 building IDs and 188,187 exterior vertices
the horizontal residual was 1.32 × 10⁻⁹ m RMS, maximum 4.08 × 10⁻⁹ m.
This tests numerical consistency after decimetre quantization. It places
no bound on mapping, simplification or vertical error.

Of the 28,422 building exterior parts, 15,827 carried source heights,
647 were floor-based, 4,984 used class defaults and 6,964 used the
fallback. The coverage index attributed all 3,844,001 unique grid
points to USGS 1 m 3DEP via Mapterhorn 0.0.13 (88 zoom-15 WebPs,
6,368,668 bytes). Output spacing is 5 m, range −2.7 to 567.8 m,
zero missing, 172 shared borders compared by TerraBake.
The generic source table says NAVD88. [USGS documents regional datum
exceptions](https://www.usgs.gov/faqs/what-projection-horizontal-datum-vertical-datum-and-resolution-a-usgs-digital-elevation-model).
Do not infer agreement with a local tide gauge or interpret the zero
ocean cells as surveyed depths. Gaia uses separate NOAA topobathymetry.

## Integration audit

The source inventory covered the tracked Rust, JavaScript, C#, C headers,
build scripts, configuration, SQL, specification and documentation trees.
There are 148 Rust files and 67,475 Rust lines in this revision.
Focused manual review and execution covered the Linux and WASI pipelines
below. Vendored viewer internals, historical OpenSpec proposals and
Windows/Unity bindings received structural review only. This is not a
line-by-line assurance review or a test of the Windows distribution.

* **Native compiler.** [native/lib.rs](https://github.com/OldSlash/TerraBake/blob/1be785c9e9574dfe16b81ecef32e993bd97d7f7a/native/lib.rs)
  exposes `Args`, `run(&Args, &AtomicBool)`, `read_city` and
  `DesktopPanel`. The same library powers the CLI and C ABI. The private
  configuration, filesystem layout and dynamic DuckDB linkage make an
  isolated CLI a smaller integration surface for fetching and baking.
  Gaia reads resulting city files through the separate Rust library.
* **Acquisition.** native/acquire.rs selects GeoParquet groups by box,
  using STAC and HTTP byte ranges to S3. It reuses footers and partial
  downloads. native/db.rs binds DuckDB directly for native filtering,
  ordering and inspection. Raw types are building, segment, water,
  land, land cover, land use and infrastructure. Optional place,
  building part and connector fetches have different downstream uses.
  Building-part acquisition does not imply individually baked roof parts.
* **Geometry.** native/grid.rs uses the WGS84 transverse Mercator
  Krüger series through fourth order with scale 1. The point anchor
  (-157.837°,21.292°) is a corner. East and north axes use 0.1 m integer
  units, tile indices use floor division, and west/south edges belong
  to the tile. City files keep buildings whole by bounding-box centre.
  Other layers can be cut into pieces. Planet grid mode instead uses
  overlapping one-degree longitude strips with their own origins.
  Gaia must reconcile strip duplicates before global paging.
* **Feature rules.** native/raw.rs and geometry.rs classify, simplify
  and quantize. Defaults omit footprints below 10 m² and holes below
  20 m². native/network.rs stores roads and rail, per-vertex relative
  elevations, and bridge, tunnel, level, width, indoor and covered
  spans. Deck heights and grades are inferred, unsuitable for clearance
  guarantees. native/lines.rs and verify/seams.rs preserve continuity
  information at cuts. Water polygons and lines supply map features.
  They are neither tidal boundaries nor hydrodynamic inputs without
  validation. Vegetation includes mapped trees and green polygons.
  The optional GLB forest trees are procedurally generated.
* **Storage.** native/codec.rs and reader/src/codec.rs share a Parquet
  envelope with JSON metadata, group byte ranges, CRC-32 and zstd
  compression (default level 19). The citymap schema stores layer, block,
  kind, origin, part sizes and roles, delta coordinates and optional typed
  fields for heights, spans, graph and line cuts. Use `--ids`. The
  .ids.tsv and .sources.parquet sidecars join by layer and zero-based
  layer ordinal. Each source record has first_dataset and datasets.
  The ID can occur in multiple tiles. E.g. 17,808 segment rows correspond
  to 15,963 unique IDs. Retain the release and all pieces.
* **Independent reader.** [reader](https://github.com/OldSlash/TerraBake/tree/1be785c9e9574dfe16b81ecef32e993bd97d7f7a/reader)
  is a standalone crate. Its Rust `read_file` and `read_memory`
  verify selected groups and return absolute quantized points.
  Mask bit zero selects buildings, ALL selects 11 city layers.
  `snapshot::pin` addresses published snapshots. Neither the reader
  nor the GLB exporter needs DuckDB. Both depend on Arrow and Parquet.
  These stay outside Gaia's headset runtime.
* **Elevation.** native/elevation.rs chooses Japan's GSI multilevel PNG
  or Mapterhorn based on coverage. GSI uses 256 px signed RGB centimetres
  with 0x800000 missing. Mapterhorn uses 512 px WebP, packed RGB/256
  minus 32768 metres, and a PMTiles coverage index. native/terrain/sample.rs
  bilinearly samples pixel centres and tries coarser levels when needed.
  The cityterrain schema stores one block per tile with 201 × 201 points
  ordered south to north and west to east, sharing border samples.
  Heights are i32 deltas in 0.1 m units from the west neighbour or,
  at row starts, the previous row start, with the first point absolute.
  Source index zero is missing. Other values are one-based into metadata.
  Preserve cut anchors when draping connected geometry.
* **Browser.** native/browser.rs and ordered.rs replace network, storage,
  threading and DuckDB with a WASI host and Rust sort. The browser baker
  built as a 49,918,224-byte debug wasm32-wasip1 executable. All eight
  synthetic Node host tests passed, including native parity, retries,
  resumption and unsupported commands. This test is independent of
  browser WebXR and the Gaia wasm32-unknown-unknown viewer.
* **Other consumers.** glb/src exports geometry through `export`
  and terrabake-glb with optional KHR_mesh_quantization. The viewer
  uses its own JS reader. client targets Windows WebView2. devkit
  provides synthetic fixtures and integration tests. World plans,
  joining, snapshot publishing and the local panel are optional.
  Runtime paging, bathymetry, datum policy, physical identity, XR and
  visibility belong in Gaia. Upstream improvements would include
  portable error tests and dataset-specific vertical datum validation.

### Test status

The stock workspace run with `cargo test --locked --workspace --no-fail-fast`
passed 164 tests, failed two and ignored one online test. The failures
were `bake_without_a_fetch` and `terrain` in devkit/tests/stops.rs.
Windows expects OS error 3, Linux returns ENOENT 2. The script changes
only those expectations in a temporary archive. The compiler checkout
has no tracked modifications. The adjusted temporary suite passed 166
tests. The one ignored network test passed when run separately. The
independent reader passed 15 tests. GLB passed 106 with four ignored.

## Licences and handoff

[TerraBake source](https://github.com/OldSlash/TerraBake/blob/1be785c9e9574dfe16b81ecef32e993bd97d7f7a/LICENSE)
is MIT, copyright 2026 Aleksandr Bogdanov. Include its licence when
shipping the reader or compiler. Keep the [third-party notices](https://github.com/OldSlash/TerraBake/blob/1be785c9e9574dfe16b81ecef32e993bd97d7f7a/THIRD-PARTY-NOTICES.md)
and verify the actual Linux dependency set before binary distribution.
DuckDB itself is MIT and contains separately licensed components.
Gaia distributes acquisition scripts here, without binaries or maps.

[Overture's layer attribution](https://docs.overturemaps.org/attribution/)
lists Base, Buildings and Transportation under ODbL. Check each future
theme and release separately. In this area, preserve OpenStreetMap
contributors, Microsoft Global ML Building Footprints and TomTom
credits under ODbL 1.0 and ESA WorldCover's CC BY 4.0 credit.
The [upstream handoff rules](https://github.com/OldSlash/TerraBake/blob/1be785c9e9574dfe16b81ecef32e993bd97d7f7a/DATA-LICENSE.md)
cover city tiles, derivative databases and GLB. Display the exact
generated credit lines. Supply NOTICE.txt, set.json, source metadata,
applicable [ODbL terms](https://opendatacommons.org/licenses/odbl/1-0/)
and any required accessible corresponding database or change files.
Keep terrain separate and include terrain.NOTICE.txt. The terrain
notice credits public-domain USGS data and Copernicus WorldDEM-30
under its own licence even though the latter supplied zero points.
Check Mapterhorn's redistribution and commercial terms before release.

### Map elevation verification

Run `TERRA_TARGET=/mnt/games/gaia-build/terra scripts/terra-elevation.py`
after a full terrain bake. Pillow decodes the original z15 WebP tiles.
PROJ converts each 5 m local grid node back to geographic coordinates.
The script samples the global pixel grid and compares decimetre checksums
to the native CLI dumps. All 96 matched across 3,878,496 samples including
shared edges. Height quantization error against the source interpolation
was 0.0237974 m RMS and 0.05 m maximum. This says nothing about the
absolute vertical datum or the accuracy of the underlying survey.
