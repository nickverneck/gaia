# Phase 3 · Terrain readiness

The Bevy adapter now admits terrain independently of aerial imagery and vegetation. A [second pass](#tile-preparation-and-memory) reduced the storage retained by the static viewer for geographic and visual CPU data by 36%. Both changes use the same geographic package, NOAA heights, shore queries and ocean adapter.

## What the host can rely on

A resident leaf exposes its full-resolution samples, boundary index and base meshes immediately. The ground starts with a fallback color. A completed photo updates the material in place. A 64 × 64 vegetation mask can add a canopy batch independently. LOD replacements keep completed resources and active requests. Holding L only changes the ground material.

Each optional layer has two concurrent reads on WASM and three on native, separate from the terrain queue. See [browser scheduling](browser.md) for the updated read-ahead limits and work allowance. All three queues use the current tile priorities. Evicting a leaf drops its tasks. A browser may finish a transport already in progress. A missing or invalid optional file leaves the base leaf in place. Failed details are retried on a future load of that leaf. A stalled request still occupies its own slot until completion or eviction.

The CPU and GPU budgets admit physical leaves and base meshes first, then optional payloads in priority order, then parent previews. Excess detail is dropped until reload to avoid repeated reads. Canopy geometry can also be rebuilt from a retained mask on an LOD change. These limits cover retained payloads. In-flight buffers, allocator overhead, shared materials and driver allocations consume additional memory.

- Use `Terrain::sample` or `boundary` at the desired point to establish geographic availability. Missing data stays unknown.
- `pending_terrain()` counts active leaf jobs including mesh rebuilds. `pending_detail()` counts queued and active optional jobs. `in_flight()` includes both plus parent jobs. `load_seconds` now measures time to base leaf admission.
- The example publishes `window.gaiaStream` with job counts, successful leaf loads, resident photos, cumulative optional failures and the latest MSL depth reading from the half-second status update. `gaiaIdle` still waits for optional work.

## Honolulu test

On Chromium at 1180 × 780, Playwright intercepted the JPEG and vegetation requests at the stock offshore camera. Build `db801fb` had **5 of 64 leaves** after eight seconds of withholding both layers following the first status update (9.307 s from navigation). The new build reached **64 of 64** while both layers remained blocked (3.037 s from navigation). The old viewer could already query depth at this camera. The improvement is availability of the other leaves.

| Step | Active or queued optional jobs | Resident photos | Failed optional files | Depth m MSL at sea level |
|---|---:|---:|---:|---:|
| Both layers blocked | 118 | 0 | 0 | 44.585284 |
| Masks released, photos blocked | 59 | 0 | 1 | 44.585284 |
| Both released | 0 | 58 | 2 | 44.585284 |

The test corrupted one mask and one JPEG. All 118 optional URLs were requested once each. The depth readings matched exactly before rounding. The test checks LOD debug switching too. These are application scheduling checks on loopback. Shared network bandwidth and browser connection limits can still affect terrain.

## Performance checks

Same hardware and settings as the [Phase 2 runs](phase2.md#browser). Each column is a single run. Cold and warm Chromium timings include startup, all 64 leaves, previews and optional work with default compression. Frame intervals include display pacing. The blocked test above is separate.

| Measurement | Phase 2 full | Phase 3 |
|---|---:|---:|
| Native uncapped median / P99 ms | 4.04 / 4.92 | 3.86 / 5.52 |
| Native 3.6 km traversal median / P95 / P99 / max ms | 3.821 / 4.676 / 5.108 / 6.003 | 3.788 / 4.519 / 5.559 / 6.674 |
| Traversal peak RSS KiB / sampled GPU MiB | 624,992 / 253 | 659,416 / 253 |
| Chromium cold / warm ready ms | 5,324 / 2,358 | 3,182 / 2,157 |
| Chromium moving P99 cold / warm ms | 40.3 / 39.2 | 43.4 / 40.4 |

The static Vulkan capture at 1891 × 1051 retained exactly the same 440,655 triangles, 244 batches, 24,623,078 CPU bytes and 16,748,198 GPU bytes. Peak RSS was 634,700 KiB and sampled graphics memory was 257 MiB. Traversal completed 109 leaf loads, 45 evictions and 11 LOD rebuilds with zero primary failures. Chromium used ANGLE on the RTX 3080. Cold and warm WASM linear memory ended at 65,536,000 and 65,404,928 bytes. The four browser stops and two IWER sessions passed including terrain fallback, head motion, triggers, movement and origin shifts. No physical headset was tested.

Readiness improved in this sample. Motion P99 and traversal RSS increased. Profile canopy preparation, concurrent decoding and GPU uploads before increasing concurrency or expanding the working set. Canopy construction currently runs on the main schedule on mask arrival or LOD replacement, with at most 256 candidates per tile.

## Reproduction

Use the [prepared workspace](../README.md#run-the-prepared-workspace) with the Phase 2 Honolulu package. From the repository root run the following, with the browser server in a separate terminal.

```bash
export CARGO_TARGET_DIR=/mnt/games/gaia-build/view CARGO_BUILD_JOBS=4
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
CARGO_TARGET_DIR=/mnt/games/gaia-build/core cargo run --release --locked -p gaia-cli -- validate
CARGO_TARGET_DIR="$CARGO_TARGET_DIR/native" scripts/desktop.py --compare
RELEASE=1 scripts/web.sh serve
```

```bash
export GAIA_HARDWARE=1
node web/streaming.mjs
node web/measure.mjs
node web/desktop.mjs
scripts/web.sh test
```

For the historical hold test, point `GAIA_URL` at a server running the Phase 2 WASM build and run `GAIA_BASELINE=1 GAIA_HARDWARE=1 node web/streaming.mjs` from the current checkout. This mode releases both layers together after eight seconds.

## Tile preparation and memory

Commit `70b2508` compared with `818c082` on the same archived Honolulu data. The package, visual settings, camera route and cache limits stayed fixed. Linux perf samples from the CLI benchmark showed repeated geodetic transforms, triangle normals and gzip inflation among the largest CPU costs. Inspecting decoded vector capacities found 9.52 MB of unused height capacity, 6.12 MB in feature arrays and 4.55 MB in visual lists alone.

- The renderer computes one f64 origin and tangent basis per tile mesh, one latitude and ellipsoid radius per row, and one longitude sine/cosine pair per column. It reuses path storage across features.
- The decoder uses the compressed slice directly as a buffered reader and trims spare capacity after validation. The 32 MiB decompressed limit remains. The compiler and wire format are unchanged.
- The release build optimizes `gaia-core` for speed. Other crates retain the existing size setting. WASM grew from 75,379,457 to 75,388,224 bytes. The effect of the code changes and build profile is measured together.

### Results

Five runs per binary in alternating order. Values are medians of per-run statistics. [CLI observations](phase3/cli.jsonl) and [Vulkan observations](phase3/traversal.jsonl) include every run. The CLI measures base meshes for every tile at each step. Vulkan uses the full viewer including imagery, façades, vegetation, shoreline detail and previews.

| Measurement | Before | After |
|---|---:|---:|
| Decode ms/tile, median / P99 | 0.4423 / 10.0283 | 0.3976 / 7.9663 |
| Mesh step 1 ms/tile, median / P99 | 0.6474 / 3.3649 | 0.2026 / 1.0486 |
| Mesh step 2 ms/tile, median / P99 | 0.1942 / 1.8394 | 0.0527 / 0.6223 |
| Mesh step 4 ms/tile, median / P99 | 0.0747 / 1.1801 | 0.0215 / 0.4636 |
| Sum of decoded allocations, Honolulu bytes | 59,153,880 | 36,022,716 |
| Sum of decoded allocations, southeast bytes | 71,078,146 | 42,196,270 |
| 64-leaf static viewer CPU payload bytes | 24,623,078 | 15,768,358 |
| 64-leaf static viewer GPU payload bytes | 16,748,198 | 16,748,198 |
| Native traversal median / P95 ms | 3.834 / 4.611 | 3.893 / 4.722 |
| Native traversal P99 / max ms | 5.901 / 6.707 | 5.606 / 6.773 |
| Native traversal peak RSS KiB | 640,480 | 630,096 |
| Native process CPU seconds including startup | 7.415 | 7.294 |

Full-detail median mesh preparation fell 68.7%. The static Vulkan view retained 440,655 triangles in 244 batches at 1891 × 1051. Each 360-frame, 3.6 km traversal completed 109 loads, 45 evictions and 11 LOD rebuilds with no failures or fallback tiles. P99 ranged from 5.27 to 14.85 ms before and 5.48 to 5.99 ms after. The median of the P99 readings fell 5%. Median and P95 intervals rose slightly. These samples do not establish a general frame-rate improvement. Summed allocation sizes count capacities across the entire package, while the viewer holds a subset. Allocators may retain released memory.

Three hardware Chromium WebGL2 cold/warm pairs per build on the same RTX 3080. Values are medians. The [browser observations](phase3/browser.jsonl) list median, P95, P99 and maximum intervals in milliseconds in each frame array.

| Measurement | Before cold / warm | After cold / warm |
|---|---:|---:|
| Ready ms | 3,341 / 2,091 | 3,228 / 2,292 |
| Moving median ms | 33.4 / 33.3 | 33.4 / 33.4 |
| Moving P99 ms | 42.4 / 40.5 | 42.6 / 39.9 |
| End WASM linear memory MB | 65.08 / 65.54 | 59.57 / 60.49 |
| End JS heap snapshot MB | 10.94 / 10.01 | 10.68 / 10.08 |

Linear memory fell in every run. The warm startup median increased by 201 ms, with a range of 2,024–2,391 ms after the change. One warm JS heap snapshot reached 29.39 MB. These measurements exclude GPU and browser process memory. Profile the warm startup path and main-thread decoding of dense tiles before increasing coverage.

### Accuracy checks

The two builds emitted identical SHA-256 digests over the mesh comparison stream for each package. This covers local positions, normals, texture coordinates, colors, indices and canopy batches at steps 1, 2 and 4 with coastal refinement, draping and façades enabled. It checks CPU geometry before Bevy packing. Package validation checked 565 shared edges in Honolulu and 913 in the overlapping southeast package.

| Package | Tiles | Mesh comparison SHA-256 |
|---|---:|---|
| Honolulu | 300 | `f4b2fc4d9652fd625042e9cc116700f88428cdc8af7a8195fcd41111355408e6` |
| Southeast | 480 | `9f3eaf94db55c1f0c3c89b78f65a02883786f8c0faada9cf6647038b7e21d70d` |

The projection regression compares every emitted ground vertex to pointwise ENU at three latitudes including both poles, with an antimeridian crossing and a missing sample. The decode regression checks the JSON round trip, retained allocation sizes and rejection of a truncated gzip trailer. All 27 workspace tests, release core tests, formatting and Clippy passed. The hardware browser passed the stalled and corrupt optional data test, the four-stop Honolulu smoke test, five southeast stops with JPEG imagery and both IWER sessions. Physical testing remains postponed.

The coastal mesh check retained all 8,018 Honolulu and 14,275 southeast wet/dry grid edges at both refined steps, including shared boundaries. All parent preview samples and perimeters matched the source grids. The unmodified packages total 43,452,932 and 62,599,782 bytes respectively, excluding corrections.

### Repeating the comparison

Run in a prepared Gaia checkout. The earlier snapshot `9fa90b4` adds the comparison tools to the unchanged `818c082` runtime. Use a separate source directory for the old build. Both binaries read the prepared assets from the current working directory.

```bash
set -eo pipefail
export CARGO_BUILD_JOBS=4
cache=/mnt/games/gaia-build
work=$(mktemp -d "$cache/pair.XXXXXXXX")
mkdir "$work/before"
git archive 9fa90b4 | tar -x -C "$work/before"
ln -s "$(realpath ../okeanous)" "$work/okeanous"
for side in before after; do
    src=$PWD
    if [[ $side == before ]]; then src=$work/before; fi
    (
        cd "$src"
        export CARGO_TARGET_DIR="$cache/core"
        cargo build --locked --release -p gaia-cli
        cargo build --locked --release -p gaia-core --example mesh_check
        cp "$CARGO_TARGET_DIR/release/gaia" "$work/cli-$side"
        cp "$CARGO_TARGET_DIR/release/examples/mesh_check" "$work/check-$side"
        export CARGO_TARGET_DIR="$cache/view/native"
        cargo build --locked --release -p gaia-bevy
        cp "$CARGO_TARGET_DIR/release/gaia-bevy" "$work/view-$side"
    )
    for region in world southeast; do
        "$work/cli-$side" validate --directory "assets/$region"
        "$work/check-$side" "assets/$region" | sha256sum > "$work/$region-$side.sha256"
    done
done
for region in world southeast; do
    diff "$work/$region-before.sha256" "$work/$region-after.sha256"
done
scripts/compare.py --cli "$work/cli-before" "$work/cli-after"
scripts/compare.py "$work/view-before" "$work/view-after"
for region in world southeast; do
    CARGO_TARGET_DIR="$cache/core" cargo run --release --locked -p gaia-core --example coast -- "assets/$region"
done
python3 scripts/phase2-check.py
```

For paired browser tests, use the same installed web dependencies for both builds. Build the old viewer in the scratch checkout and use two loopback servers. If the current server is already running on port 8086, skip launching that instance.

```bash
ln -s "$PWD/assets" "$work/before/assets"
ln -s "$PWD/web/node_modules" "$work/before/web/node_modules"
export CARGO_TARGET_DIR="$cache/view" RELEASE=1
(cd "$work/before" && scripts/web.sh build)
scripts/web.sh build
python3 -m http.server 18086 --directory "$work/before/web" --bind 127.0.0.1 > "$work/before.log" 2>&1 &
python3 -m http.server 8086 --directory web --bind 127.0.0.1 > "$work/after.log" 2>&1 &
for port in 18086 8086 8086 18086 18086 8086; do
    GAIA_URL="http://127.0.0.1:$port/" node web/measure.mjs
done
GAIA_URL='http://127.0.0.1:8086/?directory=southeast&compressed=0' GAIA_HARDWARE=1 node web/desktop.mjs
```
