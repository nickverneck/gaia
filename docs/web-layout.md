# WebGL2 startup and vertex layout

In the Honolulu viewer, switching between four combinations of mesh attributes caused Bevy to compile and link four PBR programs while tiles arrived. At `8f61a21` the browser uses one program for all four combinations. This removes three stalls. The first program still blocks the browser.

## Evidence and tradeoffs

The [WebGL trace](phase3/links.jsonl) from `aeb24ab` shows four separate cold loading intervals of 156–174 ms. The vertex inputs were position and normal alone, with UV, with UV and color, then with color alone. Fragment sources were 90–94 thousand characters. In those intervals existing shader and program status calls took 68–83 ms each in aggregate. The new build linked one program during streaming, with a 199 ms interval and 82 ms in status calls in the instrumented run. Total page links fell from ten to seven. These are observations of main-thread calls. The trace adds overhead and cannot separate driver, GPU and browser scheduling time.

On WASM the adapter packs 24 bytes per vertex. It leaves positions as Float32x3 and uses Bevy's packed normals, Unorm16x2 UVs with a per-mesh range, and Unorm8x4 colors. Missing colors become opaque white. Materials without textures get unused UVs. Only buildings with source UVs receive the facade material. Normalized UV storage keeps repeating windows through Bevy's range transform. Physical queries, index values and geographic packages are unchanged. Native builds retain the variable layouts. The budget counts actual packed vertex and index bytes.

The default Honolulu view has 228 resident batches. With the previous layout and the new telemetry, retained CPU payload was 12,139,058 bytes and estimated GPU payload was 13,541,816 bytes. With the shared layout these were 12,139,058 and 13,843,848 bytes (+2.23% GPU). An experimental shared layout with full float UVs used 15,372,492 GPU bytes. At Waikiki the packed version reduced GPU payload from 14,132,232 to 13,925,112 bytes across 235 batches. The mix of buildings and untextured geometry determines the cost. These are retained asset budgets, excluding in-flight buffers, allocator overhead and driver memory. WASM module size grew from 75,426,018 to 75,430,204 bytes.

## Paired runs

[Raw startup observations](phase3/layout.jsonl) compare `aeb24ab` with the release implementation in `8f61a21` on December 28, 2026. Chromium 159 used ANGLE OpenGL on an RTX 3080 at 1180 × 780 via loopback. Three fresh browser contexts per version each made a cold visit and a warm repeat. Each visit included a jump to Waikiki. Cold here means a new browser profile, with system caches left intact. No GL hooks or CPU profiling ran during these measurements.

Values are medians of three runs, before → after, in milliseconds. Ready starts at navigation or jump and ends at 64 leaves with all queues idle. Frame intervals start with the first viewer status. Mesh work sums synchronous shoreline indexing, mesh generation and packing over the load.

| View | Ready | Frame P95 | Worst interval | Intervals >50 ms | Mesh work |
|---|---:|---:|---:|---:|---:|
| Honolulu cold | 3227 → 2731 | 154.0 → 24.1 | 185.4 → 187.0 | 4 → 1 | 51.1 → 61.1 |
| Honolulu warm | 1804 → 1565 | 101.0 → 25.0 | 106.4 → 117.6 | 4 → 1 | 38.8 → 50.8 |
| Waikiki cold | 857 → 793 | 25.3 → 25.2 | 30.9 → 26.6 | 0 → 0 | 37.2 → 44.2 |
| Waikiki warm | 723 → 772 | 29.4 → 26.0 | 31.6 → 29.6 | 0 → 0 | 32.8 → 43.7 |

Cold readiness improved by 15.4% and warm by 13.2%. The first leaf took 1569 → 1588 ms cold. The warm jump regressed by 49 ms and packing costs rose. Warm WASM linear memory at readiness changed from 54,984,704 to 52,428,800 bytes in Honolulu and 59,703,296 to 57,212,928 in Waikiki.

A separate single traversal per version with 180 moving intervals gave warm median / P99 of 16.7 / 25.0 ms before and 16.8 / 26.5 ms after. Both cold traversals transferred 11,019,453 world bytes. This sample establishes no steady-state speedup. Next investigate Bevy and wgpu options for the one remaining synchronous link and profile packing on dense leaves before increasing coverage. Moving the link earlier could shift the pause into initialization without reducing total work.

## Regression checks

All 24 observations agreed on triangle count, photo count and unrounded MSL depth per site. Honolulu had 348,908 triangles, 59 photos and 44.585284 m depth. Waikiki had 338,548 triangles, 60 photos and 13.445680 m depth after 42 new leaves. This checks consistency against the previous build. Survey accuracy was outside this test.

The four fixed desktop browser captures had matching camera and status text. Mean absolute RGB differences on a 0–255 scale were 0.0663 offshore, 0.0112 at Waikiki, 0.1042 at the harbor and 0.0050 in the city. The comparison includes the animated ocean, whose time was uncontrolled. The extended southeast route passed with uncompressed imagery. The blocked and corrupt optional layer test passed, as did two IWER sessions with motion, triggers and rebasing. No physical headset testing was performed.

Native Vulkan covered 3.6 km with 109 loads, 45 evictions, 11 LOD rebuilds and zero failures or fallbacks. Its 360 intervals had median / P95 / P99 / maximum of 4.229 / 5.336 / 5.846 / 7.156 ms. All 30 workspace tests, native and WASM Clippy, and five Node decompression tests passed.

## Reproduce

From the [prepared workspace](../README.md#run-the-prepared-workspace), use the [paired build commands](browser.md#reproduce) through launching the two servers, replacing `32924c5` with `aeb24ab` in the archive command. Leave the current checkout on the new version. Then run the following in the repository root.

```bash
set -e
export GAIA_HARDWARE=1
for port in 18086 8086 8086 18086 18086 8086; do
    GAIA_URL="http://127.0.0.1:$port/" node web/startup.mjs
done
mkdir -p raw/shaders/{before,after}
for mode in before after; do
    port=8086
    links=1
    if [[ $mode == before ]]; then port=18086; links=4; fi
    export GAIA_URL="http://127.0.0.1:$port/"
    GAIA_EXPECT_LINKS=$links node web/pipelines.mjs
    node web/measure.mjs
    node web/desktop.mjs
    cp web/artifacts/{standard,city,harbor,waikiki}.png "raw/shaders/$mode/"
done
unset GAIA_URL
node web/streaming.mjs
scripts/web.sh test
GAIA_URL='http://127.0.0.1:8086/?directory=southeast&compressed=0' node web/desktop.mjs
GAIA_UNCAPPED=1 GAIA_TRAVERSE=1 CARGO_TARGET_DIR=/mnt/games/gaia-build/view/native cargo run --locked --release -p gaia-bevy
```

For a direct payload comparison on this checkout, run `GAIA_SHARED_LAYOUT=0 RELEASE=1 scripts/web.sh build`, then `node web/startup.mjs`. Restore with `RELEASE=1 scripts/web.sh build` and repeat. The old release lacks the new counters. For detailed diagnostic traces use `GAIA_TRACE=1 GAIA_CPU=raw/shaders/view node web/pipelines.mjs`. The link assertion counts all links in animation intervals ending with viewer telemetry available. It is specific to the stock Honolulu scene and the pinned renderer.
