# Gaia

Gaia is a Rust geographic simulation SDK with a working Honolulu coastal example. Stream prepared land, buildings and infrastructure in Bevy. Query elevation, depth and wet/dry conditions without a renderer. Okeanous supplies the moving water. This is a regional prototype for simulation only. Do not use it for navigation.

[WebGL2 startup](docs/web-layout.md) · [Browser scheduling and measurements](docs/browser.md) · [Phase 3 streaming](docs/phase3.md) · [Phase 2 results and comparisons](docs/phase2.md) · [Original baseline](docs/results.md) · [Data and accuracy](docs/data.md) · [TerraBake audit](docs/terrabake.md) · [Design](docs/design.md) · [Controls and XR testing](docs/explorer.md)

![Native Vulkan capture from offshore Honolulu](docs/phase2/full.png)

© Overture Maps Foundation (release 2026-12-16.0), © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright) via Overture and Geofabrik, Global ML Building Footprints licensed by Microsoft under the Open Database License, data from TomTom, © ESA WorldCover project 2020 / Contains modified Copernicus Sentinel data (2020) processed by ESA WorldCover consortium (CC BY 4.0). City database under [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). Terrain and bathymetry from CIRES, University of Colorado Boulder (2014), [NOAA NCEI CUDEM](https://doi.org/10.25921/ds9v-ky35) 1/9 arcsecond Honolulu subset 2021v1, accessed 2026-12-26. Imagery by USDA-FSA Aerial Photography Field Office via NOAA Office for Coastal Management. [NAIP dates and terms](docs/imagery.md). Keep the generated source records and notices.

## Run the prepared workspace

Run from the repository root. On the development machine the compiled assets are in `assets/world` and cached builds live on the second drive. A fresh checkout needs the acquisition steps below. Rust 1.100.1 and wasm32-unknown-unknown are pinned. The workspace expects the adjacent Okeanous checkout. The XR adapter and WXR come from pinned Git dependencies.

```bash
cd /home/nick/dev/rust/gaia
export CARGO_BUILD_JOBS=4
export CARGO_TARGET_DIR=/mnt/games/gaia-build/core
cargo run --locked --release -p gaia-cli -- doctor
cargo run --locked --release -p gaia-cli -- inspect --region honolulu
cargo run --locked --release -p gaia-cli -- sample --lat 21.306 --lon -157.870
cargo run --locked --release -p gaia-cli -- validate
cargo run --locked -p gaia-okeanous --example harbor
CARGO_TARGET_DIR=/mnt/games/gaia-build/view/native cargo run --release --locked -p gaia-bevy
```

Move with WASD, look with arrows, change altitude with Q/E, accelerate with Shift and drop to sea level with Space. Use 1–4 for the start, harbor, Waikiki and city. With `GAIA_DIRECTORY=southeast` press 5 for the eastern coast. Hold L to see LOD. The desktop program opens a native window.

```bash
npm ci --prefix web
CARGO_TARGET_DIR=/mnt/games/gaia-build/view RELEASE=1 scripts/web.sh serve
```

Open [Chromium WebGL2](http://127.0.0.1:8086/), [southeastern Oahu](http://127.0.0.1:8086/?directory=southeast) or [IWER Quest 3 emulation](http://127.0.0.1:8086/?iwer). Choose **Enter VR** in the emulator. Once built, restart just the server with `python3 -m http.server 8086 --directory web --bind 127.0.0.1`. The CLI also supports `gaia explore` and `gaia explore --webxr` from the repository root. See [the explorer guide](docs/explorer.md) for HTTPS and hardware tests.

## Rebuild from source

Allow about 20 GB for separate Rust targets, temporary files and dependency caches. Set the paths below to a writable volume. The data scripts need Python 3.12+, uv and curl. TerraBake needs Git, tar, a C toolchain, pkg-config and OpenSSL. The tested viewer uses X11, Vulkan, Chromium and Node. The web build requires wasm-bindgen-cli 0.2.130.

The full [imagery and coastal build](docs/phase2.md#run-and-reproduce) needs an extra 80 MB of NAIP ranges and optionally 73.4 MB of eastern data. The NOAA and Geofabrik download is about 176 MiB. TerraBake estimated another 63.7 MB for Overture groups plus metadata, a 28.2 MB DuckDB archive and up to 100 MB for elevation. Overture releases rotate. Keep the original cached inputs for reproducibility. The default script verifies the upstream revision and estimates the area before fetching. No paid API is required.

```bash
cd /home/nick/dev/rust/gaia
export CARGO_BUILD_JOBS=4
export CARGO_TARGET_DIR=/mnt/games/gaia-build/core
export TERRA_TARGET=/mnt/games/gaia-build/terra
export TERRABAKE_DIR="$(realpath -m ../../gaia-research/TerraBake)"
uv run scripts/data.py
scripts/terrabake.sh estimate
scripts/terrabake.sh bake
# Use the original Overture acquisition date when replaying cached inputs.
acquired=$(date -u +%F)
CARGO_TARGET_DIR="$TERRA_TARGET" cargo run --locked --manifest-path tools/import/Cargo.toml -- "$TERRABAKE_DIR/data/baked/honolulu" "$acquired"
cargo build --locked --release -p gaia-cli
scripts/phase2.sh honolulu
"$CARGO_TARGET_DIR/release/gaia" validate
```

For the optional 480-tile package, sparse Aloha Tower overlay and verification see [phase 2 reproduction](docs/phase2.md#run-and-reproduce). Use `scripts/terrabake.sh city` for just the city. NOAA supplies both land and seabed in the viewer. After staging, all Gaia bakes work offline. The optional OSM path needs only `uv run scripts/data.py`. Use separate output directories for different variants. The compiler replaces individual tiles atomically and publishes the index last. It does not clean stale files or provide atomic replacement of a live set.

```bash
"$CARGO_TARGET_DIR/release/gaia" bake --provider osm --lat 21.3069 --lon -157.8583 --radius-km 2 --directory raw/harbor
"$CARGO_TARGET_DIR/release/gaia" validate --directory raw/harbor
```

## Reproduce validation and performance runs

```bash
cargo fmt --all -- --check
CARGO_TARGET_DIR=/mnt/games/gaia-build/view cargo test --workspace --locked
CARGO_TARGET_DIR=/mnt/games/gaia-build/view cargo clippy --locked --workspace --all-targets -- -D warnings
scripts/terra-check.py
scripts/terra-elevation.py
uv run scripts/data_check.py --package assets/world --chart
scripts/benchmark.sh
CARGO_TARGET_DIR=/mnt/games/gaia-build/view/native scripts/desktop.py
# With the optimized server running in another terminal
node web/streaming.mjs
node web/startup.mjs
GAIA_EXPECT_LINKS=1 node web/pipelines.mjs
node web/desktop.mjs
scripts/web.sh test
```

See [TerraBake reproduction](docs/terrabake.md) for upstream tests, WASI, GLB and selective reads. The source checkout and generated sets remain outside the Gaia Git history.
