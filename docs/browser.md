# Browser tile scheduling and gzip decoding

The browser viewer at `ca47646` uses the same compiled tiles as `32924c5`. Keep the entire wasm-bindgen output directory when deploying, including `pkg/snippets`. No extra service, cross-origin isolation or GPU feature is required.

## Runtime behavior

Gaia starts with two browser leaf slots. After four leaves have loaded the queue expands to five slots for the rest of the session. Reads can overlap, including while a leaf waits to build its mesh. Only one synchronous leaf stage runs at a time. The queue checks elapsed time after each JSON decode or shoreline and mesh preparation step. When the allowance is spent, queued work waits for the next Bevy update. Dropping a waiting task cancels its place in the queue. Any network request or browser decompression already submitted can finish.

The host can change `gaia_bevy::BrowserBudget` before PostUpdate on WASM. Its default is 5 ms. The viewer uses 8 ms for desktop browser exploration and 3 ms when immersive. Zero lets one stage run each update. **These are soft limits.** A single stage can exceed them. They exclude browser decompression, optional imagery, canopy construction, preview meshes, GPU uploads and rendering. Physical headset performance remains unverified.

The browser can prepare two coarse preview groups at a time. Each optional layer can queue up to five jobs but holds only two concurrent reads, preserving terrain progress under blocked imagery. Native builds keep three leaf tasks, three tasks per optional layer and one preview group.

For gzip members up to 2 MiB uncompressed, the browser helper snapshots the borrowed WASM input before yielding and streams the result into a length-checked buffer. It reads through the end of the stream to catch CRC failures. Larger inputs and browsers without the streaming API use Rust gzip. Both paths enforce a 32 MiB decoded limit and call the same Rust tile validator. Corrupt primary tiles still use the existing terrain-only backup. The extra JS output buffer is bounded per job. Browser stream internals and in-flight buffers are outside the retained tile budgets.

The adapter uses the already locked `async-lock` 3.5.0 and `wasm-bindgen-futures` 0.4.80 directly on WASM. Both are MIT OR Apache-2.0. No external project code or new geographic data was imported.

## Measurement

The [individual observations](phase3/startup.jsonl) cover four variants. Three rounds rotated the order of the original build (`before`), the five-slot scheduler at `0bf6fd1` with Rust gzip forced (`rust`), and that same build with the browser API (`five`). A subsequent three runs measured the final staggered queue with the browser API (`after`). Runs concurrent with compiler checks were excluded. Each sample started a fresh hardware Chromium context at 1180 × 780 on an RTX 3080 using ANGLE OpenGL. The cold and warm passes shared that context. Each pass waited for the Honolulu view to become idle with 64 leaves, then jumped to Waikiki and waited for all layers again. Warm means a second navigation with normal HTTP caching. It includes application initialization and any network revalidation. The tests used loopback HTTP.

### Results

Medians in milliseconds across three runs for each variant. Ready means the viewer reported 64 leaves and all queues idle. Startup times include page initialization. The Waikiki interval starts when the jump is requested.

| Time to ready | Before | Five slots, Rust gzip | Five slots, browser gzip | Final |
|---|---:|---:|---:|---:|
| Honolulu cold | 3,267 | 3,000 | 2,904 | 2,933 |
| Honolulu warm | 2,083 | 1,751 | 1,750 | 1,820 |
| Waikiki cold | 1,082 | 812 | 713 | 736 |
| Waikiki warm | 985 | 822 | 686 | 689 |

The scheduler accounted for most of the warm startup gain. Holding the scheduler constant, browser gzip reduced the warm Honolulu synchronous decode total from 225.4 to 116.5 ms. The same comparison reduced warm Waikiki decode time from 205.4 to 107.0 ms. These values exclude asynchronous inflation. The largest individual warm decode on the final build took a median 6.9 ms in Honolulu and 9.5 ms in Waikiki. A single dense leaf can exceed the viewer's update allowance.

| Loading intervals, median of each run's P95 / maximum in ms | Before | Final |
|---|---:|---:|
| Honolulu cold | 163.1 / 176.0 | 175.6 / 176.7 |
| Honolulu warm | 97.5 / 101.2 | 100.0 / 106.9 |
| Waikiki cold | 48.2 / 50.6 | 40.5 / 42.4 |
| Waikiki warm | 43.2 / 45.9 | 42.1 / 49.6 |

Opening all five slots immediately raised the median warm startup maximum to 175.3 ms. A frame trace showed the long gap when the first group of meshes appeared. Staggering the initial requests brought this down to 106.9 ms at a cost of 70 ms in time to ready compared with the unthrottled five-slot build. Warm startup still had a longer maximum than the original build. The [follow-up measurements](web-layout.md) isolate first-use program linking and compare the new shared layout. The current data cannot attribute those stalls to the GPU alone.

The final WASM module is 75,426,018 bytes, up from 75,388,224. At warm readiness median WASM linear memory changed from 54.72 to 55.25 MB in Honolulu and from 60.03 to 59.83 MB in Waikiki. This excludes JavaScript and driver memory.

Across the 48 observations the initial camera always had 348,908 resident triangles, 59 photos and depth 44.585284 m. Waikiki loaded 42 new leaves, reaching 338,548 triangles, 60 photos and depth 13.445680 m. Depth comparisons matched before rounding. Both sites use the package MSL reference. The browser helper produced byte-identical output to Node zlib on all 1,560 primary and backup files across the overlapping 300- and 480-tile packages. The two sessions in the WebXR emulator passed, including the corrupt primary tile test. A separate test held the optional reads and corrupted one image and one vegetation mask. All 64 terrain leaves remained available.

The timing fields in `window.gaiaStream` report synchronous leaf work in the preceding update interval. `decodeMs` includes JSON validation and allocation. Rust gzip time is included only when Rust handles the compressed bytes. The browser API's asynchronous work and copying into Blob storage are excluded. `meshMs` includes the shoreline index, geometry generation and packing. `largestDecodeMs` measures the longest individual synchronous decode. The previous build lacked these counters. Their missing values are recorded as null. The frame interval samples start at the first reported viewer status and cover loading. They do not represent steady-state GPU timing.

### Native regression check

All 29 Rust tests passed, with Clippy clean on native and WASM. The final 3.6 km Vulkan traversal completed 109 loads, 45 evictions and 11 LOD rebuilds with no failed or fallback tiles. Its median / P95 / P99 / maximum frame intervals were 3.878 / 5.018 / 6.054 / 11.847 ms. This was a smoke run. One earlier traversal logged an unresolved shader import during Okeanous startup. Two follow-up sea-level captures and the final traversal did not repeat it. The water surface was visible in the inspected capture. No sibling code was changed.

## Reproduce

Use the [prepared workspace](../README.md#run-the-prepared-workspace). Build both versions with the same installed browser dependencies. These commands create a scratch snapshot and use the existing Okeanous checkout read-only.

```bash
set -eo pipefail
cache=/mnt/games/gaia-build
work=$(mktemp -d "$cache/browser-pair.XXXXXXXX")
mkdir "$work/before"
git archive 32924c5 | tar -x -C "$work/before"
ln -s "$(realpath ../okeanous)" "$work/okeanous"
ln -s "$PWD/assets" "$work/before/assets"
ln -s "$PWD/web/node_modules" "$work/before/web/node_modules"
export CARGO_TARGET_DIR="$cache/view" CARGO_BUILD_JOBS=4 RELEASE=1
(cd "$work/before" && scripts/web.sh build)
scripts/web.sh build
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p gaia-bevy --locked --target wasm32-unknown-unknown -- -D warnings
node web/inflate.test.mjs assets/world assets/southeast
```

Start the two loopback servers in separate terminals or reuse the existing ones. The following shell commands use the same `work` variable as above. Omit the southeast arguments and test if only Honolulu is installed.

```bash
python3 -m http.server 18086 --bind 127.0.0.1 --directory "$work/before/web" >"$work/before.log" 2>&1 &
python3 -m http.server 8086 --bind 127.0.0.1 --directory web >"$work/after.log" 2>&1 &
export GAIA_HARDWARE=1
node web/streaming.mjs
scripts/web.sh test
GAIA_URL='http://127.0.0.1:8086/?directory=southeast&compressed=0' node web/desktop.mjs
for mode in before rust after after before rust rust after before; do
    case $mode in
        before) GAIA_URL=http://127.0.0.1:18086/ node web/startup.mjs ;;
        rust) GAIA_RUST_GZIP=1 node web/startup.mjs ;;
        after) node web/startup.mjs ;;
    esac
done
```

The commands above compare the two endpoints and force the final build to use Rust gzip for a compatibility check. To repeat the intermediate experiment, build `0bf6fd1` in a second scratch directory via the same archive procedure. Point the Rust and browser gzip cases at that build for the three rotating rounds, then run `GAIA_TRACE=1 node web/startup.mjs` three times on the final viewer. This optional trace prints the first twelve samples to stderr. The reference run used Chromium 159, Node 26 and the hardware WebGL2 path. Do not compare the timings with software rendering.
