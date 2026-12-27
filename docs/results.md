# Honolulu implementation report

26 December 2026, Arch Linux, AMD Ryzen 7 2700X, 16 logical CPUs, 32 GiB RAM, RTX 3080 10 GiB, driver 620.85.02. [Reproduction commands](../README.md), [dataset terms](data.md), [upstream tests](terrabake.md), [architecture and limits](design.md), [controls and headset checklist](explorer.md).

## What runs

The prototype covers **21.25–21.40° N, 157.95–157.75° W**. Terrain and seabed occupy a 20 × 15 grid of 0.01° tiles. TerraBake city coverage is the central 12 × 8 km around 21.292° N, 157.837° W, supplemented by OSM piers and coastline. The package covers Honolulu Harbor, Waikiki and Diamond Head. It does not cover all of Oahu.

| Layer | Parts |
|---|---:|
| Building exteriors | 28,422 |
| Roads | 17,950 |
| Bridges | 305 |
| Harbor and pier features | 669 |
| Vegetation | 4,225 |
| Water and coastline | 1,651 |
| Other transport | 186 |

53,408 parts refer to 50,575 distinct IDs. IDs can recur across cuts and semantic spans. Buildings use extruded footprints with roof triangulation and interior rings. They lack surveyed facade, roof and landmark detail. See the [height provenance breakdown](terrabake.md#validation).

![Native sea-level capture with Okeanous](sea-level.png)
![Chromium WebGL2 at Honolulu Harbor](harbor.png)
![Chromium WebGL2 at Waikiki](waikiki.png)
![IWER stereo capture](stereo.png)
![Terrain LOD diagnostic](lod.png)

Images use the [attributions and licensing terms in the explorer guide](explorer.md#actual-native-captures). For simulation only. Do not use for navigation.

## Acquisition and compilation

[TerraBake](https://github.com/OldSlash/TerraBake/tree/1be785c9e9574dfe16b81ecef32e993bd97d7f7a) was built from revision `1be785c9e9574dfe16b81ecef32e993bd97d7f7a`. Its MIT software license is separate from the data licenses. The native CLI runs in isolation with DuckDB 2.0.1. Gaia uses the upstream Rust reader in its own importer workspace. The browser never fetches DuckDB or compiles geographic datasets.

First Overture and Mapterhorn fetches took 17.48 and 5.33 s respectively. Their native dev-profile bakes took 24.13 and 114.69 s. Repeats took 20.19 and 93.41 s. All 384 tile and sidecar files matched. The upstream city and terrain Parquet files totaled 3,174,650 and 1,974,635 bytes. The 96-tile set including notices, sidecars and reports totaled 8,476,920 bytes. See [upstream measurements](terrabake.md#repeatability-and-benchmarks) for RSS, throughput, CPU utilization, selective layer reads and GLB size and export timing. The dev-profile city importer took 2.63 s, 16,160 KiB peak RSS, reproducing the same staged JSONL.

The actual viewer elevation is NOAA CUDEM 2021v1, preserving one local MSL grid across land and seabed. The Overture 2026-12-16.0 features and the Geofabrik 2026-01-01 supplement are ODbL data with additional upstream credits. Optional GEBCO 2024 and USGS 3DEP checks remain separate. NOAA and OSM transfer durations were not captured. Cached preparation took 25.42 s and 504,276 KiB peak RSS.

### Gaia release compiler

Single runs with cached staged inputs, Rust 1.100.1 size-optimized release, OS caches left intact. Each bake also writes a terrain-only fallback for every tile. Width is fixed at 0.01°. Resolution varies independently. The 64-cell set was rechecked after the compiler library extraction with an identical full directory comparison.

| Cells per edge | First output s | Peak RSS KiB | CPU % of one core | Primary bytes | Diamond Head m MSL |
|---:|---:|---:|---:|---:|---:|
| 32 | 1.209 | 173,700 | 99.09 | 11,082,883 | 220.16 |
| **64** | **1.229** | **181,180** | **99.05** | **15,620,047** | **229.10** |
| 128 | 2.962 | 209,868 | 98.73 | 33,229,085 | 229.58 |

The 64-cell run produced 244 primary tiles/s. In-place repeat took 1.434 s and a fresh-directory repeat 1.666 s. The compiler currently recomputes before comparing compressed bytes. The three outputs matched. The index SHA-256 was `0a6bf712b074847405b9c6ffc165aaa574c2c1fc6df7dbde044587414ca375a1` with the stated acquisition dates. The compressed primary files represent 44,929,603 bytes of JSON (2.88×). Fallbacks added 6,167,030 bytes. The complete served world is 21,864,172 bytes, excluding WASM and scripts. The separate OSM-only 2 km harbor bake produced 23 tiles in 0.220 s.

### One file read per tile, native release

| Grid | File median ms | Decode median / P95 / P99 ms | Finest mesh median / P95 / P99 ms |
|---|---:|---:|---:|
| 32 | 0.012 | 0.202 / 10.557 / 13.215 | 0.254 / 2.231 / 3.309 |
| 64 | 0.017 | 0.694 / 9.841 / 13.721 | 1.024 / 2.744 / 4.010 |
| 128 | 0.037 | 2.651 / 12.546 / 16.933 | 4.004 / 6.084 / 7.635 |

The 64-cell sweep used 13,916 KiB peak RSS. Summed decoded tile allocations across the whole region would be 59,153,880 bytes. At LOD steps 1, 2, 4, the region totals were 3,062,198 / 1,189,734 / 416,516 triangles and 94,375,800 / 44,716,152 / 16,433,184 vertex and index bytes. Median generation times were 1.024 / 0.320 / 0.125 ms. These totals are offline comparisons across all tiles. They are not per-frame draw counts. JSON decoding still has expensive dense tiles. Browser main-thread costs, precompiled mesh playback, alternate tile widths and a direct storage comparison at equivalent detail need further profiling.

## Desktop and XR

The native release capture used Vulkan at 1891 × 1051 with 64 resident tiles, 395,739 resident triangles, 5,954,770 bytes read, 24,178,406 bytes of estimated tile allocations and 16,087,596 bytes of vertex/index payload. Process peak was 640,336 KiB RSS. Sampled process graphics memory peaked at 255 MiB. Bevy's main opaque pass averaged 0.032 ms CPU and 1.138 ms GPU during that synchronized run. These are pass diagnostics. Total GPU time, hardware draw calls and per-eye timing have not been measured.

| Run | Median ms | P95 ms | P99 ms | Max during traversal ms |
|---|---:|---:|---:|---:|
| Default presentation, idle | 33.34 | 33.82 | 34.08 | — |
| Default presentation, moving | 33.343 | 33.824 | 34.307 | 36.407 |
| AutoNoVsync, idle | 3.73 | 4.05 | 4.24 | — |
| AutoNoVsync, moving | 3.690 | 4.112 | 4.245 | 4.690 |

Xwayland reported 29.98 Hz. Timings are frame intervals after initial fill. Stationary statistics cover 100 frames and traversal covers 360 frames at 10 m east per frame. Faster rendering increases simulated travel speed. The default traverse finished at 21.282200°, −157.830309°. Including initial fill there were 109 completed loads, 45 evictions, 11 LOD rebuilds and no failed or fallback tiles. Resident hits were 23,801 of 25,408 requested tile-frames (93.68%). It read 8,352,357 bytes in 13.147 s (0.635 MB/s) with 44.15 ms mean and 222.58 ms maximum request-to-observed-completion latency. Peak was 600,776 KiB RSS and 253 MiB sampled graphics memory.

The uncapped traversal hit 77.71%, read the same bytes in 2.018 s (4.14 MB/s), and recorded 21.21 ms mean and 389.88 ms maximum load latency including startup. Peak RSS was 761,176 KiB. A low frame interval does not guarantee scenery arrived in time.

```bash
export CARGO_TARGET_DIR=/mnt/games/gaia-build/view/native
scripts/desktop.py
GAIA_UNCAPPED=1 GAIA_CAPTURE=/tmp/gaia-uncapped.png "$CARGO_TARGET_DIR/release/gaia-bevy"
GAIA_UNCAPPED=1 GAIA_TRAVERSE=1 "$CARGO_TARGET_DIR/release/gaia-bevy"
```

Chromium 159 ran the release WASM (75,075,609 bytes after wasm-bindgen, before HTTP compression) with WebGL2 through SwiftShader. The plain browser test loaded the start, Waikiki and harbor, each with 64 tiles. IWER simulated Quest 3. The separate emulator test recovered a deliberately corrupted primary via terrain fallback, verified stereo views with 64 mm separation, head pose changes, two triggers, thumbstick movement, six rebases and session restart. The run reported no XR errors. Software rendering was very slow, about 2.8 fps in the recorded sample. Physical Quest 3 and Steam Frame remain untested. No trusted LAN HTTPS endpoint was configured. **Standalone 72 Hz remains unverified.**

## Geography and simulation checks

- 13 workspace tests passed. Strict Clippy passed for the workspace and isolated importer. TerraBake had two Windows-specific assertion failures on stock Linux. See the [portable rerun](terrabake.md#test-status).
- ECEF checks passed at 1 μm tolerance against independent PROJ values. The 3,857,000.781 m San Francisco–Honolulu geodesic test used 4,000 steps. Maximum projected point discrepancy at a frame change was 0.0763 mm. This is a coordinate test without Pacific scenery.
- All 565 shared edges matched exactly. [Independent projection checks](terrabake.md#validation) found 4.08 × 10⁻⁹ m maximum numerical residual after quantization. This measures transform consistency only.
- Against 187,500 original NOAA cells, median / P95 absolute resampling differences were 0.029 / 0.253 m below MSL and 0.155 / 1.283 m on land. Maximum land difference was 18.786 m. The compiled grid returned −12.802 m for the harbor basin, −15.060 m at the entrance and +229.096 m near Diamond Head's summit. See [controls and datum caveats](data.md#checks-and-interpretation).
- The Okeanous adapter initialized 400 local control volumes from the actual harbor DEM. 359 were wet. Two solver steps advanced one second with zero volume change to six decimal places. The interactive renderer uses analytical waves, independently of this solver check.

## Next development phase

Prioritize browser decode and upload latency, conservative distant coverage under the cache cap, geoid and shoreline validation, and hardware profiling before enlarging the dataset. Then expand along the southern coast and to the rest of Oahu. The current demo still lacks a parent terrain pyramid, seamless multi-region paging, calibrated vessel integration and an end-to-end physical headset test. See [design limits](design.md) for collision and provider coverage.
