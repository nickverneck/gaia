# Velia comparison and decisions

Source review of [lucid-lake/velia at 1b529f5b7a6c5092804797aa32bbb6479c4b72bf](https://github.com/lucid-lake/velia/tree/1b529f5b7a6c5092804797aa32bbb6479c4b72bf). Paths below refer to this revision. Inspected the v2 implementation and shared preprocessing and simulation modules. Executed the upstream height codec in isolation. No Velia code, data or branding is distributed here.

[LICENSE](https://github.com/lucid-lake/velia/blob/1b529f5b7a6c5092804797aa32bbb6479c4b72bf/LICENSE) covers Lucid Lake Labs code under MIT, copyright 2026. [NOTICE.md](https://github.com/lucid-lake/velia/blob/1b529f5b7a6c5092804797aa32bbb6479c4b72bf/NOTICE.md), ATTRIBUTION.md and LICENSES separate trademarks, restricted generated assets, ODbL map data, federal source datasets, Apache-2.0 Basis transcoder, MIT Ultra-Water and other upstream works. Check applicable file-level notices before any reuse. The geographic comparison uses [TerraBake's actual compiler and reader](terrabake.md) and Gaia at 9962faa.

## Geographic techniques

Cost estimates below cover an independent implementation. Both targets means native Vulkan and browser WASM/WebGL2 consumers of a native bake. WebGPU compute is optional.

| Source paths and observed behavior | Comparison and decision | Cost and limits |
|---|---|---|
| `tools/terrain/build_tahoe.py` warps 3DEP, DDS-55 and NLCD to local transverse Mercator, combines heights relative to lake level, interpolates gaps and eases local surveys into a wider model. | **Adopt** a common bed/land surface as in Gaia CUDEM. **Reject** inferred shelves, aerial depth guesses and lake-level offsets for physical queries. TerraBake Mapterhorn heights alone lack surveyed bed continuity here. | Low for one source, high to tie multiple vertical datums. Both targets. A smoothed shelf can hide grounding hazards. |
| `v2/terrain/{levels,sample,worker}.js` uses nested 1/2/10/32/96 m grids, phone grids first, bilinear CPU/GPU twins and a 12-texel edge blend. | **Adapt** coarse-first asynchronous visual refinement to Gaia tiles. Keep physical queries independent. Avoid clamping out-of-coverage coordinates or replacing an entire named region slot. | Medium on both. Reduces wait for distant silhouettes but parent/child overlap consumes memory and blended elevations bias shorelines. |
| `v2/terrain/{quadtree,decode}.js`, `v2/render/terrain.js` use dilated min/max bounds, frustum tests, instanced 33² quadrant grids, horizontal distance and odd-to-even morph over the last 14% of range. Height derivatives and baked normal maps support shading. | **Benchmark first** against Gaia stitched borders, screen error and CPU meshes. Preserve geographic indexing. **Reject** unconditional omission of bed below −60 m. | High. WebGPU storage buffers require a separate WebGL2 attribute or texture path. Morph proof depends on square grids and range ratios. Steep faces and multiple observers need tests. |
| `tools/ground/{fetch_naip,naip_frame,build_drape}.py` fetches dated RGB+NIR USGS NAIP Plus TIFF windows, warps from EPSG:26910, fits a local offset, masks water using near infrared and DEM, grows shore colours into masked pixels and matches exposures. | **Adapt** small windows, pixel-centre-aware warp, water exclusion before filtering and dated source records. Gaia had terrain colours, TerraBake provided city geometry. Do not transfer Tahoe imagery, its fitted shift or its CRS to Honolulu. | Medium native bake, cheap sampling on both. Tide, acquisition year, shadows and building lean can move apparent boundaries. Masking reduces blue fringes but cannot remove baked shadows reliably. |
| `src/naip-layout.js`, `v2/terrain/photo.js`, `v2/render/{ground,terrain}.js` use north-first edge extents, WebP, 256² tiles, nearest-first refinement, 2/32 m desktop or 4/64 m mobile, premultiplied edges, box-filtered compute mips and anisotropic footprint sampling. Flight mode uses 512² modulo slots, 8×8 windows and coarse-first tiers. | **Adapt** UV convention, prefiltered tiles, bounded residency and fallback colours. **Defer** copying the flight window budget. WebP saves transfer only. | Medium on both with offline mips. Two RGBA8 layers + mips cost about 55 MiB desktop and 14 MiB mobile. Flight array alone is about 597 MiB by `drapeGpuBytes`. Use device-specific blocks only with fallback. |
| `tools/terrain/build_tahoe.py` differences of Euclidean distance transforms, half-cell adjustment, negative in water, 0.5 m signed steps. `v2/sim/shoreField.js` separately indexes sparse travel-time tiles. | **Adapt** signed distance, wet mask and slope to CUDEM. Replace repeated local scans where worthwhile. Preserve datum, sign and valid radius. | Medium. Both use bilinear queries. Need neighbouring halo or regional bake to avoid seams. Sample spacing limits accuracy. Wave travel belongs in Okeanous. |
| `v2/forest/{format,scatter,lod,near}.js`, `v2/render/{forest,canopy}.js` combine measured crowns, hashed jitter, cover/height exclusions, mesh-to-card transitions, stable inverse-square thinning, canopy fallback and GPU indirect draws. | **Adapt** deterministic placement from Gaia's TerraBake vegetation labels, terrain and water exclusions. **Defer** species and LiDAR crowns without Hawaiian observations. | Medium CPU bake and instancing on both. WebGL2 needs CPU culling. Distant imagery can carry canopy without double shading. Land cover alone cannot locate individual trees. |
| `v2/render/buildings.js`, `v2/towns/buildings.js` instance near/far parts and filter procedural window grids towards mean colour at distance. | **Adapt** stable façade variation on existing TerraBake footprints and roof triangles. Retain courtyards and replaceable visual records. | Medium on both. Avoid per-window geometry and speculative gables. Shader work increases per pixel. No claim of measured materials. |

## Terrain codec experiment

`v2/terrain/decode.js` recovers unsigned codes from gzip-compressed high and low residual planes. `v2/terrain/pack.js` implements LSZ, predicting left + above − diagonal and entropy-coding residuals using local magnitude and sign contexts. A separate cover mode tests neighbouring class equality. **Benchmark first** led to **defer** for Gaia. LSZ preserves input codes exactly but the Tahoe conversion uses 5 cm steps from −600 m, unsuitable for global bathymetry. The comparison executed Velia's unmodified pack and unpack functions on 300 independent Honolulu fallback grids of 65² heights.

| Height array only | Bytes | Node median / P95 ms to Float32 | Peak Node RSS KiB |
|---|---:|---:|---:|
| JSON + gzip | 5,688,410 | 0.4060 / 0.4499 | 78,764 |
| Float32 + gzip | 4,436,563 | 0.0818 / 0.0990 | 80,588 |
| LSZ | 967,534 | 0.8929 / 1.1098 | 78,764 |

Arch Linux, Ryzen 7 2700X, Node 26.15.1. Separate processes, one warmup sweep and one timed in-memory sweep. RSS includes V8 and all compressed arrays. JSON and Float32 use Node default gzip, excluding metadata and features, so these figures differ from Rust package decoding. Input codes round-tripped, maximum elevation delta from quantization 0.025 m. Each technique permits random tile selection and requires decoding the selected grid before arbitrary reads. LSZ needs bounds and integrity checks before accepting untrusted data and a Rust implementation for native use.

Chromium WebGL2 reported ANGLE SwiftShader. Decoding 300 LSZ grids to integer codes took 168.9 ms total. Updating one preallocated texture 300 times with a final finish call took median 2.4 ms for R16UI and 3.4 ms for R32F over three sweeps (2,535,000 vs 5,070,000 payload bytes). These are software API wall times, excluding filtering, allocation, drawing and Gaia mesh creation. Integer heights require explicit interpolation. No hardware or headset inference.

```bash
v=/mnt/games/gaia-build/research/velia
git clone --filter=blob:none --no-checkout https://github.com/lucid-lake/velia.git "$v"
git -C "$v" sparse-checkout set v2/terrain
git -C "$v" checkout 1b529f5b7a6c5092804797aa32bbb6479c4b72bf
npm ci --prefix web
BROWSER=software node scripts/velia-bench.mjs "$v" assets/world/fallback
```

## Recommendations outside Gaia

Each **belongs in another SDK**. Review independently before adapting any implementation.

- **Okeanous**. Compare `v2/sim/{spectrum,surface,seaField}.js` and `v2/render/{water,shore,bed,caustics}.js`. Benchmark stacked Stockham FFT cascades driven by a common spectrum, sparse displacement readback with horizontal inversion and timed CPU/GPU parity checks. Test depth-dependent cascade attenuation and fetch shelter against surveyed transects. Use Gaia depth, slope and masks to test shore travel-time foam, shallow optical attenuation and refracted area-ratio caustics. Retain an analytical fallback for WebGL2 and measure readback age. Tahoe periods and thresholds are unsuitable ocean defaults.
- **Naval**. Evaluate fixed-step coupling in `v2/sim/boat.js`, propeller advance and rudder wash in `src/sim/boat/engine.js`, and terrain contact in `src/sim/boat/{ground,groundTerrain}.js`. Test grounding against uncertain depth and variable tide. Compare compliant line limits in `v2/sim/mooredBodies.js` with load and energy tests for mooring. Treat `v2/render/smallCraft.js` trim and wake as visual cues only. No validated planing or towing force model found in these paths.
- **Atmosphere**. Compare scattering LUTs and environmental lighting in `v2/render/{sky,daylight}.js`, staggered panorama updates in `v2/render/clouds.js`, gust sharing and weather transitions in `v2/sim/{weatherWind,passingStorm}.js`. Test that wind, light and cloud history remain coherent on teleports.
- **Shared rendering**. Inspect `v2/engine/{governor,quality,sweep,diag}.js`. Track GPU timestamps separately from wall intervals. Filter isolated hitches for sustained load decisions but keep them in telemetry. Test a warmup, two slow windows to reduce quality, twelve fast windows to restore and a cooldown. Feed Gaia ceilings for screen error, mip level, vegetation count, building detail, prefetch radius and byte budgets. Keep current assets until replacement, adjust one tier at a time, reserve per-eye and ocean headroom, and never downsample physical queries. A single application coordinator should arbitrate these budgets.

For a desktop hardware comparison, use `BROWSER=hardware` in the same command. On Chromium ANGLE / NVIDIA OpenGL 4.5 the 300 LSZ grids decoded in 170.7 ms and the median upload loops took 1.9 / 2.3 ms for R16UI / R32F. These use a single scratch texture, not a streamed frame. The large size reduction did not justify loss of vertical precision or a new runtime decoder.
