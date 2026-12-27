# Honolulu and southeastern Oahu · second implementation cycle

27 December 2026. [Original baseline](results.md) · [Selection memo](comparison.md) · [Velia](velia.md) · [Coastliner](coastliner.md) · [TerraBake](terrabake.md) · [NAIP](imagery.md) · [Corrections](corrections.md)

The two regions now replay deterministically, use a single measured terrain and seabed grid per region and support geographic imagery in the same Bevy viewer and WebXR host. **The cost is higher transfer volume and some longer frame intervals.** The strongest measured gains are cross-tile shoreline query speed, retained coastline detail and lower GPU payload for the same geometry.

## Camera comparisons

Unedited 1891 × 1051 Vulkan captures. The initial revision was 9962faadff409cf1d2b40ca9c8801892ec2eccbf. Both runs used the same rig at 21.28220° N, 157.86500° W, yaw −0.43 radians, the same light, fog, wave parameters and XR desktop eye offset. Aerial rig height 340 m, pitch −0.25. Sea rig height 0 m, pitch 0. Wave phase advances with wall time. Presentation changes frame pacing. Okeanous fades to the sky between 45 and 275 m of view distance in `water.wesl`, explaining the pale aerial water. No other water renderer was added.

| Before | After |
|---|---|
| [![Aerial before](phase2/before.png)](phase2/before.png) | [![Aerial after](phase2/full.png)](phase2/full.png) |
| [![Sea before](phase2/before-sea.png)](phase2/before-sea.png) | [![Sea after](phase2/sea.png)](phase2/sea.png) |

[Closer look at façades](phase2/city.png) · [Same aerial view with all building and road detail](phase2/no-maritime.png) · [Southeast extension](phase2/east.png) · [IWER stereo](phase2/stereo.png)

All views are simulations. **Do not use for navigation.** © Overture Maps Foundation (release 2026-12-16.0), © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright) via Overture and Geofabrik, Global ML Building Footprints licensed by Microsoft under the Open Database License, data from TomTom, © ESA WorldCover project 2020 / Contains modified Copernicus Sentinel data (2020) processed by ESA WorldCover consortium (CC BY 4.0). City database under [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). CIRES, University of Colorado Boulder (2014), [NOAA NCEI CUDEM](https://doi.org/10.25921/ds9v-ky35), 2021v1, public data. USDA-FSA Aerial Photography Field Office, via NOAA Office for Coastal Management, [Hawaii NAIP 9668](https://www.fisheries.noaa.gov/inport/item/69406), no published access or use constraints. Preserve the [dataset and attribution notes](data.md), generated notices and source records. No Velia or Coastliner source or graphics are bundled.

## Regional data

| | Honolulu | Southeast including Honolulu |
|---|---:|---:|
| Bounds in degrees W,S,E,N | −157.95, 21.25, −157.75, 21.40 | −157.95, 21.25, −157.63, 21.40 |
| Leaves / parent files | 300 / 88 | 480 / 136 |
| Verified equal terrain edges | 565 | 913 |
| Feature parts / distinct IDs | 53,408 / 50,575 | 53,447 / 50,614 |
| JPEG / NDVI bytes | 6,219,644 / 1,228,800 | 8,505,897 / 1,966,080 |
| Parent files, bytes | 973,626 | 1,559,953 |
| Served bytes excluding optional corrections | 43,452,932 | 62,599,782 |
| Same file set less DDS bytes | 30,303,332 | 41,560,422 |

The original 12 × 8 km city footprint is unchanged. Both packages include 28,422 building parts. Added coverage is terrain, bathymetry, NAIP, OSM coastline and piers through Hawaii Kai and Makapuu. The western and northern island remain outside the scene. The east extension requested another 44,900,118 bytes of NOAA CUDEM and 28,497,644 of NAIP. East acquisition was 2026-12-27 UTC. Additional image dates include 2022-11-29. West acquisition dates, per-source resolution and disclaimers are in the [terrain](data.md) and [image](imagery.md) records. All generated datasets remain outside Git.

The southeastern mosaic uses adjacent EPSG:9705 rasters with matching sample centers. Seven overlapping columns differed by 0.00010 / 0.03461 / 1.83049 m median / P95 / maximum. Keep the western halo unchanged and append the east beyond it. The full common area was compared sample for sample. The exterior seam has no duplicate-node crack, though real source discrepancies remain. CUDEM is local MSL. No geoid correction, tide conversion, invented beach shelf or sediment classification is implied. Original nominal 3.2 × 3.4 m samples become roughly 16 × 17 m nodes in both 64-cell packages.

## Scientific and rendering checks

- Original 13 tests passed before editing. The final workspace passed 23 tests and strict Clippy. Geodetic math is unchanged. The compiled basin, entrance and Diamond Head checks remain −12.802, −15.060 and +229.096 m MSL. Against 187,500 original cells there were no missing samples. Median / P95 / max absolute vertical resampling differences were 0.029 / 0.253 / 3.615 m submerged and 0.155 / 1.283 / 18.786 m on land. These measure resampling, not survey accuracy. The independent Capitol roof alignment diagnostic is 1.975 pixels (about 8 m). RGB edge overlap mean absolute differences were 1.646 and 1.382 out of 255.
- Adaptive tessellation splits every mixed wet/dry or missing-data block to unit stride. Fans stitch each interface and preserve perimeter samples. The coast example checks **actual triangle edges**. Of 8,018 fine wet/dry edges including shared borders, 403 and 242 appeared intact at the old steps 2 and 4. Both new levels retained all 8,018. Step 4 terrain grew from 247,200 to 307,556 triangles across Honolulu. Both levels retained 14,275 of 14,275 in the extension. The count measures fidelity to the baked grid, not a surveyed coastline. Narrow structures below grid resolution can disappear.
- Cached marching squares with a bilinear saddle decision give signed nearest distances to **known** MSL contours. Bounds prune ECEF chord queries. Slopes use neighboring resident grids. Off-level queries retrace contours. Depth always samples the physical grid. Missing tiles may hide a closer shore. Seven tile caches took 681 μs and 89,760 bytes. Across 400 Okeanous control volumes, median of 21 sweeps improved from 43.544 to 5.452 μs/query. All elevations, wetness and depths matched, 40 additional slopes resolved, 359 columns wet, zero volume change to six decimals over two solver steps. Okeanous still owns wave physics and does not consume the varying bed in its interactive analytical shading.
- The current atlas contains one extra visual level. Up to 16 groups of 2 × 2 siblings provide sparse step-4 previews behind 64 detailed leaves. Group quadrants disappear individually as leaves arrive. Preview triangles never answer depth or collision queries. No corrected leaf uses an obsolete preview. There is no recursive global pyramid, geomorphing or guaranteed persistent preview for every requested tile. Fog and frustum/horizon filtering limit distant cost. Allocation checks cover retained payloads, excluding transient tasks, material overhead and driver buffers. Browser decoding still runs on the main thread.
- Façades share a repeating mipmapped window pattern with roof swatches, inferred floor spacing and identity-seeded wall colors. The same exterior and courtyard triangles are retained. Canopy uses 64² near-infrared greenness combined with positive elevations, neighborhood checks and deterministic jittered selection. There is at most one illustrative crown per 4 × 4 mask cells. Step 2 uses a nested subset and step 4 relies on imagery. Crowns expand into one batch per leaf, without individual draws or true hardware instancing. Grass can resemble forest spectrally. Neither façades nor trees represent surveyed individual assets.
- [Corrections](corrections.md) can add, move and replace parts, update elevations across boundaries, attach higher-quality visual references and assign names with evidence and attribution. Tests changed four tile pairs in a disposable copy, reproduced them exactly and rejected five invalid patches. The separately opt-in Aloha Tower name overlay was exercised natively. It preserved the 440,655 resident triangles and GPU payload. The initial renderer does not yet load photogrammetry or splats.

## Performance

Arch Linux, Ryzen 7 2700X, RTX 3080 10 GiB, driver 620.85.02. Rust 1.100.1, Bevy 0.20.1, wgpu 30.0.2, wasm-bindgen 0.2.130, Chromium 159. [SDK revisions](design.md). These are individual runs, not statistical guarantees. OS caches were left intact. The [historical](results.md) and [reproduced](comparison.md) baselines differ. Comparisons below use the rerun.

| Cached compiler stage | Honolulu s | Southeast s |
|---|---:|---:|
| Visibility bake (original Honolulu maritime 1.013) | 1.087 | 1.486 |
| Imagery and mask | 8.017 | 12.773 |
| Optional BC1 chains | 1.681 | 1.946 |
| Parent groups | 1.046 | 1.522 |

Peak stage RSS was 295,224 and 336,376 KiB respectively. Visibility compiler CPU was 99% of one core. Timings exclude input downloads, staging and validation. Fresh output directories matched **every byte** of both prepared packages, excluding separately applied corrections. Original acquisition and cache timestamps must be preserved to reproduce those source dates. Index SHA-256 values were `382bb6a26fb9f1c1d8108a89765741aaf5a850caa839e10e038b42b35162cefb` and `eef4a0e20a0b07a9ac6c2760513e98b598988f05da91c45f2124e296cd780243`.

The 300-tile native release sweep gave median/P95/P99 decode 0.451/7.536/11.494 ms against 0.464/6.800/9.027 ms. Finest base mesh preparation was 0.650/2.095/3.240 ms against 0.614/1.857/2.413 ms. This isolates the original CLI mesh path before optional layers and GPU packing. No general decode speedup established. [Codec measurements](velia.md) favor keeping the existing lossless grids over introducing a custom lossy codec.

### Maritime visibility

The optional native profile considers 16 × 16 source sample blocks. Candidate eye positions cover wet and unknown cells, including inland water. It uses an upper bound on horizon reach, footprint extent, maximum ground plus feature height, projected height at 900 px/radian and a 450 m near zone. At three intermediate distances an occluder must clear the ray bundle with vertical and horizontal margins. Large and tall buildings, elevated road spans, bridges, harbors, landmarks and all terrain are protected. Assumptions are regional (≤0.5° span within ±60° latitude), a 5 m eye and a static MSL. Visible objects from aerial cameras or outside the region may be missed. This is a conservative heuristic, not a proof of navigability or visibility. The conventional profile keeps vector detail at all steps.

| Profile | Base package bytes | Step 2 triangles / batches | Step 4 triangles / batches |
|---|---:|---:|---:|
| Conventional | 21,840,425 | 1,331,798 / 501 | 851,798 / 501 |
| Existing maritime | 21,864,172 | 1,189,734 / 468 | 416,516 / 442 |
| Visibility | 21,878,618 | 1,058,158 / 487 | 476,859 / 483 |

The CLI comparison holds geometry generation constant. All three produce 3,062,198 triangles at step 1. Only `max_step` differed in the decoded tiles. The new profile saves 44.0% of coarse triangles versus conventional and retains more distant features than the older maritime profile. At the stock aerial camera, switching on profile filtering reduced resident triangles by 19.2%, mesh batches by 12 and GPU payload by 5.78 MB. It saved **zero texture bytes** and slightly increased package size. The median frame did not improve. Resident batch counts are proxies, not measured hardware draw calls.

### Vulkan

AutoNoVsync intervals in milliseconds after fill. Captures use frames 101–200, traversal 360 frames at 10 m/frame east. The application sampled process graphics memory with nvidia-smi about every 200 ms. The otherwise identical intermediate build without Bevy mesh packing reached 513 MiB graphics and 26.31 MB payload. Octahedral normals, normalized byte colors and eligible 16-bit indices reduced that to 257 MiB and 16.75 MB. Positions retain full local float precision. Driver allocation sizes can change in steps.

| Run | Median / P95 / P99 ms | Resident triangles | GPU payload MB | Peak RSS KiB | Graphics MiB |
|---|---|---:|---:|---:|---:|
| Baseline | 3.96 / 4.20 / 4.37 | 395,739 | 16.09 | 612,476* | 255* |
| Full, BC1 | 4.04 / 4.75 / 4.92 | 440,655 | 16.75 | 633,924 | 257 |
| JPEG to RGBA | 3.84 / 4.81 / 5.06 | 440,655 | 35.43 | 632,288 | 513 |
| Imagery off | 3.76 / 4.59 / 5.40 | 440,655 | 13.45 | 626,576 | 257 |
| Façades off | 3.89 / 4.51 / 5.17 | 440,655 | 13.74 | 626,172 | 257 |
| Vegetation off | 3.96 / 4.82 / 5.08 | 439,199 | 16.72 | 623,372 | 257 |
| Parents and coastal splits off | 3.88 / 4.78 / 5.14 | 385,891 | 15.84 | 627,288 | 257 |
| Profile filtering off | 3.77 / 4.19 / 5.29 | 545,419 | 22.53 | 628,404 | 257 |
| Extended package, same start | 3.85 / 4.76 / 5.02 | 440,663 | 16.75 | 633,228 | 257 |
| Extended, eastern view | 3.88 / 4.75 / 5.62 | 236,218 | 6.77 | 604,980 | 255 |

*Baseline memory comes from the synchronized run. Full synchronized RSS was 631,752 KiB, 255 MiB graphics, 24,623,078 retained CPU bytes. Median/P99 intervals were 33.34/35.00 ms against 33.34/34.04. The synchronized main opaque pass averaged 0.0476 ms CPU and 1.2927 ms GPU versus 0.0315 and 1.5985. These are pass diagnostics, not whole-frame times. The uncapped full process consumed 5.867 CPU seconds over 2.390 wall seconds including startup. A run at a different tiled window resolution was excluded.

| 3.6 km traversal | Median / P95 / P99 / max ms | Resident requests | Completed MB / seconds | Mean / max load ms |
|---|---|---:|---|---|
| Baseline uncapped | 3.635 / 4.124 / 4.596 / 4.692 | 78.1% | 8.35 / 2.00 | 21.17 / 332.44 |
| Full uncapped | 3.821 / 4.676 / 5.108 / 6.003 | 72.2% | 14.29 / 2.32 | 27.67 / 554.82 |
| Baseline synchronized | 33.354 / 33.827 / 34.533 / 34.967 | 93.7% | 8.35 / 13.18 | 45.68 / 305.63 |
| Full synchronized | 33.328 / 34.330 / 34.719 / 39.053 | 93.1% | 14.14 / 13.60 | 48.05 / 460.87 |

109 completed leaf loads, 45 evictions, 11 rebuilds and no failed or fallback leaves per run. Full uncapped peak 624,992 KiB RSS, 253 MiB graphics. Completed transfer averaged 6.17 MB/s uncapped and 1.04 MB/s synchronized, including previews, excluding cancelled requests and index. Load latencies include startup and frame quantization. Travel speed varies by presentation. The first priority for further work is **decoupling optional texture readiness from leaf admission** and profiling dense browser tiles before expanding northward. Faster request completion and lower motion P99 are still needed.

### Browser

Chromium WebGL2, ANGLE NVIDIA OpenGL 4.5, loopback Python HTTP server, new browser context then same-context second navigation. 1180 × 780 viewport, XR host scale 0.6. Time to 64 leaves and idle includes application initialization, 75,366,486 bytes of WASM before transport compression and asset acquisition. The movement sample holds Shift+D across 180 animation frames after 100 idle frames. First response and warm cache timings vary. World transfer includes resource-timing estimates for header traffic.

| Run | Ready ms | Idle median / P99 ms | Moving median / P99 / max ms | World transfer MB |
|---|---:|---|---|---:|
| Baseline cold | 4,248 | 33.4 / 34.5 | 33.4 / 43.6 / 45.5 | 8.51 |
| Baseline warm | 3,056 | 33.4 / 36.2 | 33.4 / 41.5 / 43.0 | 0 |
| Full cold | 5,324 | 33.6 / 36.5 | 33.4 / 40.3 / 43.4 | 12.98 |
| Full warm | 2,358 | 33.4 / 35.2 | 33.4 / 39.2 / 40.2 | 0 |

363 world resource entries including 95 DDS fetches on the cold path. Final cold/warm WASM linear memory was 66.19/64.55 MB. JS heap snapshots were 15.44/26.11 MB. These exclude driver, browser and compositor allocations. Browser process GPU residency was not isolated. Chromium successfully visited five stops in the extension with JPEG forced and four in the corrected Honolulu set. The packed viewer passed two hardware Chromium IWER sessions, 64 mm stereo separation, controller triggers, head movement, thumbstick translation, two origin shifts and a deliberately damaged tile with fallback. SwiftShader was also used for functional checks. Physical tests were postponed. No standalone refresh or thermal result follows from these numbers.

## Run and reproduce

Use the [initial acquisition commands](../README.md#rebuild-from-source) for a clean checkout. On this machine the original staged files are already present. The Honolulu image stage requests about 80 MB if uncached. Southeast adds about 73.4 MB of ranges. Reserve at least 500 MB extra for the second region and another 150 MB for replay plus Python dependencies. Keep separate build volume space for native and WASM targets. Stop readers before regenerating live packages.

```bash
cd /home/nick/dev/rust/gaia
export CARGO_BUILD_JOBS=4 UV_CACHE_DIR=/mnt/games/gaia-build/uv-cache
export CARGO_TARGET_DIR=/mnt/games/gaia-build/core
east=/mnt/games/gaia-build/southeast
scripts/phase2.sh honolulu
scripts/phase2.sh southeast "$east"
python3 scripts/aloha.py >raw/tower.json
uv run scripts/correct.py raw/tower.json
scripts/phase2.sh verify "$east"
python3 scripts/visibility.py
cargo fmt --all -- --check
CARGO_TARGET_DIR=/mnt/games/gaia-build/view cargo test --locked --workspace
CARGO_TARGET_DIR=/mnt/games/gaia-build/view cargo clippy --locked --workspace --all-targets -- -D warnings
CARGO_TARGET_DIR=/mnt/games/gaia-build/view/native scripts/desktop.py --compare
CARGO_TARGET_DIR=/mnt/games/gaia-build/view/native cargo run --release --locked -p gaia-bevy
```

For the extension, prefix the last command with `GAIA_DIRECTORY=southeast` and press **5**. Use **1–4** for the start, harbor, Waikiki and close city view. WASD moves, arrows look, Q/E changes altitude, Space drops to sea level and L shows leaf detail. The comparison script writes PNGs under `raw/captures/comparison`. Keep the desktop layout unchanged. For the initial comparison use the original unmodified 9962faa package and `scripts/desktop.py` on that revision. [Captured baseline](comparison.md).

```bash
npm ci --prefix web
CARGO_TARGET_DIR=/mnt/games/gaia-build/view RELEASE=1 scripts/web.sh serve
# From a second terminal at the repository root
node web/measure.mjs
GAIA_HARDWARE=1 scripts/web.sh test
GAIA_HARDWARE=1 GAIA_URL='http://127.0.0.1:8086/?directory=southeast&compressed=0' node web/desktop.mjs
GAIA_HARDWARE=1 GAIA_URL='http://127.0.0.1:8086/?corrections=1' node web/desktop.mjs
```

If the server is already running, use `build` in place of `serve`. Test scripts default to software Chromium except for measure.mjs. Open [Honolulu](http://127.0.0.1:8086/), [Aloha Tower name overlay](http://127.0.0.1:8086/?corrections=1), [extension](http://127.0.0.1:8086/?directory=southeast) or [IWER](http://127.0.0.1:8086/?iwer). Selection happens once at startup through `GaiaPlugin.layers`. Use 0 to disable or 1 to enable. No overlay is applied by default.

| Native variable | Browser parameter | Effect |
|---|---|---|
| GAIA_IMAGERY | imagery | Georeferenced RGB textures |
| GAIA_COMPRESSED | compressed | Use optional DDS mip chains on BC-capable devices, otherwise JPEG |
| GAIA_FACADES | facades | Stable color and window UVs |
| GAIA_VEGETATION | vegetation | Independent NDVI crown layer |
| GAIA_ADVANCED | advanced | Parent previews and wet/dry refinement |
| GAIA_MARITIME | maritime | Honor baked visual thresholds, disable to show all parts |
| GAIA_CORRECTIONS | corrections | Require a matching sparse overlay |

The app should own global quality decisions. [Velia recommendations](velia.md#recommendations-outside-gaia) and [Coastliner recommendations](coastliner.md#recommendations-outside-gaia) cover upstream ocean, naval, atmospheric and renderer work. In particular, expose long-range ocean fog controls in Okeanous and coordinate quality changes with a single host hysteresis policy. Neither change belongs in Gaia's geography model.
