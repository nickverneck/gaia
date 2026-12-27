# Selection memo before implementation

Baseline 9962faadff409cf1d2b40ca9c8801892ec2eccbf was clean. Rust 1.100.1, Bevy 0.20.1, wgpu 30.0.2, bevy_wxr 890e5faa, wasm-bindgen 0.2.130, Cargo.lock SHA256 1bfc929e04a42295b5fa22aac3e5ace277c4d85aca70e6255ccf88dd3f2bd2e9. The [original report](results.md) describes the executable and input dates. Rerun on the same host gave 13 passing tests, 565 matching edges and three identical bakes. 64-cell cached first output 1.013 s, 180708 KiB RSS. Native decode/finest mesh medians 0.464/0.614 ms. RTX 3080 Vulkan uncapped idle median/p99 3.96/4.37 ms, eastward traversal 3.635/4.596 ms, 109 loads and 45 evictions. Synchronized capture peak 612476 KiB and 255 MiB sampled graphics. Chromium hardware WebGL2 cold/warm to idle 4248/3056 ms. See web/measure.mjs.

Source keys and terms (no upstream code or graphics to be bundled)

* G is Gaia at the baseline. T is [TerraBake](terrabake.md) 1be785c9e9574dfe16b81ecef32e993bd97d7f7a, MIT for software, Overture data terms separate.
* V is [Velia](https://github.com/lucid-lake/velia/tree/1b529f5b7a6c5092804797aa32bbb6479c4b72bf), MIT, third-party assets subject to separate terms.
* C is [Coastliner](https://github.com/Bechir-Lahoueg/Coastliner-NabeulEdition/tree/85bd194a3ceec9e34667ac4bff59c7d7b1ea241e), MIT declared in package.json, missing license file. Use as conceptual reference only.

| Source and method | Existing route | Decision and cost | Benefit and limit |
|---|---|---|---|
| T reader/src/select.rs selective layer decode | G tools/import and native staging | Adopt, low, offline | Reuse geographic IDs and topology. Keep DuckDB off browser. |
| V v2/terrain/photo.js bounded drape windows, tools/ground/naip_warp.py | G palette in gaia-bevy | Adapt, medium, native + WebGL2 | Georeferenced mips tied to resident tiles. Bound GPU cost, mask seabed. Orthophoto dates and building parallax remain. |
| V v2/terrain/quadtree.js, C tools/geo/terrain.py local grids | G gaia-core index.rs BVH and stitched meshes | Adapt, medium, both | Coarser terrain during streaming. Keep geodetic leaf addresses and original depth grid. Local UTM extent cannot define a planet. |
| V v2/terrain/pack.js and decode.js predictive integer grids | G gzip JSON | Benchmark first, high, both | Potential bandwidth savings versus quantization, CPU and random access costs. |
| V v2/terrain/channel.js, C tools/geo/bathymetry.py | G CUDEM | Reject artificial channel and depth rules, both | Preserve actual missing data and datum. Defer EMODnet to Europe. |
| C src/water/shore.ts and V tools/v2-shore-bake.mjs | G full tile crossing scan | Adapt, medium, both | Cache nearest coastline geometry for repeated queries. Resolution still limited by DEM. |
| C src/structures/buildings.ts chunks and architectural variation | T footprints, G mesh.rs extrusions | Adapt, medium, both | Shared facade material avoids adding window quads. No measured facade claim. |
| C tools/geo/structures.py supplements | G Feature.visuals | Adapt, medium, offline overrides | Tile-local changes with source records, never silently treat sketches as surveys. |
| V v2/forest/scatter.js and lod.js | T vegetation polygons, G no canopy | Adapt, medium, both | Sparse deterministic cover from spectral evidence. NDVI cannot distinguish trees from grass. |
| V v2/engine/quality.js | G fixed budgets | Belongs in shared rendering, both | Central timing ownership avoids conflicting feedback loops. Expose independent layer controls. |
| V water and boat simulations, C src/water | G existing sibling adapters | Belongs in other SDKs | Keep the same reference surface for geographic queries. |

See [Velia notes](velia.md) and [Coastliner notes](coastliner.md) for detailed file traces and sibling recommendations.
