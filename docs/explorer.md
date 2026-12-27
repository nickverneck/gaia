# Coastal explorer

The executable runs from the repository root with a compiled package in `assets/world`. The crate resolves Okeanous from the adjacent checkout. It uses Bevy 0.20.1 with the XR SDK's pinned `bevy_wxr` adapter at 890e5faafc80789cfa264511290ce2c6eb981717. The desktop path uses X11 and wgpu. Browser rendering uses WebGL2 and the SDK's own browser runner. No OpenXR session starts on desktop.

```sh
cargo run --locked -p gaia-bevy
# To capture a frame, print timing and exit
GAIA_CAPTURE=/tmp/desktop.png cargo run --locked -p gaia-bevy
GAIA_SEA=1 GAIA_CAPTURE=/tmp/sea.png cargo run --locked -p gaia-bevy
GAIA_LOD=1 GAIA_CAPTURE=/tmp/lod.png cargo run --locked -p gaia-bevy

# WASM needs wasm-bindgen-cli 0.2.130. Use npm for the optional emulator.
npm ci --prefix web
scripts/web.sh serve
# In a second terminal
scripts/web.sh test
node web/desktop.mjs
```

Open [desktop browser](http://127.0.0.1:8086/) or [IWER](http://127.0.0.1:8086/?iwer). Set `RELEASE=1` to build optimized WASM. `scripts/web.sh build` stages static files only. The debug WASM is about 240 MiB before transfer compression. Tile files are compressed internally. Serve `.json.gz` as binary files without HTTP Content-Encoding to avoid transparent decompression.

WASD moves horizontally, Q/E descends or ascends, Shift speeds up and arrow keys turn or pitch. Space places the rig at sea level with desktop eyes at 1.6 m. 1–4 jump to the package start, harbor, Waikiki and city. In the southeast package 5 selects the eastern coastal view. See [phase 2 controls](phase2.md#run-and-reproduce). Hold L for green, amber and red terrain at grid steps 1, 2 and 4. The title shows rig coordinates, resident tiles and triangle count, with MSL depth or land elevation updated twice per second. In XR the left stick moves, the right stick turns and changes altitude. Pitch follows the head. This is a free camera. It passes through buildings and ground.

## Actual native captures

![Honolulu from the coastal start](desktop.png)

![From sea level with Okeanous waves](sea-level.png)

The images are simulation previews. Do not use them for navigation. The [data notes](data.md) and [TerraBake notes](terrabake.md) cover acquisition and redistribution.

© Overture Maps Foundation (release 2026-12-16.0), © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright) including the Geofabrik extract, Global ML Building Footprints licensed by Microsoft under the Open Database License, data from TomTom, © ESA WorldCover project 2020 / Contains modified Copernicus Sentinel data (2020) processed by ESA WorldCover consortium (CC BY 4.0). Database under [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). Elevation from CIRES, University of Colorado Boulder (2014), [NOAA NCEI CUDEM](https://doi.org/10.25921/ds9v-ky35) 1/9 arcsecond Honolulu subset 2021v1. Accessed 2026-12-26.

## Integration and limits

Install `GaiaPlugin::default()` after the host's normal Bevy plugins. The plugin asynchronously installs `Observer` from the package index. The host must move its rig with that observer. `Terrain::sample` and `Terrain::boundary` read full grid samples from resident tiles. Unknown data, an unloaded location or an unsupported datum can return None. The example uses local MSL zero as the rendering reference.

* The index stays resident. The scheduler traverses an ECEF bounding volume hierarchy each frame and tests Earth horizon and the union of active eye frusta. It prefetches nearby off-screen tiles, prefers the nearest visible tiles and chooses resolution from projected error at the highest eye pixel density. A 64-tile cap can truncate distant scenery. The hierarchy culls regional tile groups. Up to 16 extra groups of coarse terrain patches can cover visible locations beyond the leaf budget.
* Bevy tasks handle at most three native loads or one browser load concurrently. Dropping a task cancels processing, although an HTTP operation may finish. Browser decoding and geometry use the main thread. A corrupt or absent tile requests its terrain-only counterpart. A backup remains until eviction. A double failure allows retry after ten seconds. Existing geometry remains during LOD rebuilds. Boundaries keep full spacing but interiors can visibly change.
* The default budgets cover 64 MiB of retained tile structs and 96 MiB of mesh and terrain texture payload. Bevy bookkeeping, render targets, rounded GPU allocations, temporary jobs, browser memory and transient old buffers are outside those limits. The viewer uses the platform HTTP cache without explicit IndexedDB or OPFS persistence.
* ECEF-derived transforms use east, up and south axes. The observer shifts origin after 128 m of horizontal motion. Okeanous receives the accumulated phase offset. Its analytical simulation stays uniform and does not yet consume changing bathymetry. Real topobathymetry occludes the sheet. Above roughly 275 m, Okeanous blends distant water to sky color. No static water mesh is added.
* The example adapts Okeanous's 400 m half-width sheet and 700 m sky by widening the outer grid to 18.4 km and scaling the sky to 35 km. It bends the remote water vertices with a mean-radius quadratic curvature approximation. The analytic field is local and planar. Okeanous currently keeps its mesh component private. The shim assumes only these two meshes exist at PostStartup. An upstream extent API would remove that dependency. No sibling files changed.

## Physical test preparation

Use the SDK's trusted certificate convention with a private key outside the served directory. Python 3.14 or later supports the HTTP server TLS flags.

```sh
HOST=0.0.0.0 PORT=8443 CERT=/path/to/fullchain.pem KEY=/path/to/private.key RELEASE=1 scripts/web.sh serve
```

Open `https://YOUR-CERTIFICATE-HOST:8443/` without emulator flags on Steam Frame and Quest 3 separately. Confirm browser trust, immersive mode, stereo alignment, head and controller movement, altitude, multiple origin shifts and five session restarts. Check frame times, thermal effects and GPU timings for a sustained run. The SDK's `window.report` exposes session diagnostics. No trusted LAN certificate or physical headset was available for this test. Emulator timing cannot verify a 72 Hz device budget.

![LOD steps in the near, midrange and distant terrain](lod.png)

## Initial debug measurement

On the Arch development system the native debug build used Vulkan on NVIDIA RTX 3080 with driver 620.85.02. The 1891 × 1051 screenshot run loaded 64 tiles, 5,904,532 compressed bytes and 395,034 resident geographic triangles. Estimated retained tile structures used 21,801,349 bytes. Raw mesh payload was 16,054,248 bytes. The process reached 692,088 KiB peak RSS via Linux child resource usage and 257 MiB sampled GPU memory via `nvidia-smi` at approximately 250 ms intervals. Buffer capacity, engine allocations and sky and ocean rendering contribute beyond the payload estimates.

With `GAIA_CAPTURE`, the program waits for a nonempty idle cache, captures at idle frame 60, and reports nearest-rank frame intervals for idle frames 101–200. The desktop capture recorded median 55.52 ms, P95 74.70 ms and P99 85.08 ms. Bevy's main opaque render pass diagnostic averaged 0.555 ms CPU and 2.456 ms GPU at the end of that run. These are pass timings, separate from frame intervals. Other compilations and Chromium software rendering were running on the machine. This development measurement preceded the terrain-only retry and the 2 Hz depth display. It excludes streaming stalls and does not meet the frame target. GPU draw call counts and total critical-path GPU time remain unmeasured.

The Chromium test runs Playwright against loopback with SwiftShader and IWER 2.9.2. It records screenshots and session diagnostics under `web/artifacts/` and checks the application for WebGL and runtime errors. It injects one malformed tile to exercise fallback. Use a fresh package for performance runs without that injection.
