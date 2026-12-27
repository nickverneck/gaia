# Phase 3 · Terrain readiness

The first change separates leaf admission from aerial imagery and vegetation in the Bevy adapter. The geographic package, NOAA heights, shore queries, ocean adapter and compiler are unchanged.

## What the host can rely on

A resident leaf exposes its full-resolution samples, boundary index and base meshes immediately. The ground starts with a fallback color. A completed photo updates the material in place. A 64 × 64 vegetation mask can add a canopy batch independently. LOD replacements keep completed resources and active requests. Holding L only changes the ground material.

Each optional layer has two active slots on WASM and three on native, separate from the terrain queue. All three queues use the current tile priorities. Evicting a leaf drops its tasks. A browser may finish a transport already in progress. A missing or invalid optional file leaves the base leaf in place. Failed details are retried on a future load of that leaf. A stalled request still occupies its own slot until completion or eviction.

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
