# Sparse corrections and visual overrides

Use `uv run scripts/correct.py patch.json --world assets/world` **after** baking all layers. This produces a sparse `corrections/index.json`, replacement payloads and terrain fallbacks. Base data stays untouched. Stop readers during publication. Use a new world directory for concurrent serving. `GAIA_CORRECTIONS=1` or `?corrections=1` opts into this layer at startup. An absent, stale or displaced overlay fails the load. Reapply the patch against a new hash only after reviewing the inputs. The hash identifies the manifest, not the contents of every file.

The [executable fixture](../scripts/correction_check.py) shows the full JSON structure. It uses invented geometry only in a temporary copy. Run `uv run scripts/correction_check.py --gaia "$CARGO_TARGET_DIR/release/gaia"`. No synthetic corrections are supplied for the real scene.

- Set `base_sha256` to the hex digest of the exact base index. Provide a unique source record including version, ISO acquisition date, coverage, resolution, license, attribution, restrictions, URL, EPSG:4326 and matching vertical datum. Every change records its tile and evidence (surveyed, mapped, estimated or manual). Keep the overlay manifest with the data. It records per-node and visual provenance in `changes`.
- `add` accepts a source-prefixed new ID. `replace` preserves the feature ID and can move ownership via `to`. Use the zero-based `part` among matching IDs in the current tile, in patch order. Supply the entire path in longitude, latitude, ground elevation metres. Include all ring starts after the exterior in `holes` and omit closing duplicates. Replacements must restate holes and offsets. Building roofs are retriangulated. Use Harbor for a pier, Water for a vector coastline and Bridge with decimetre offsets for a deck.
- `elevation` accepts `nodes` as [column, row, metres] from the northwest. Matching shared nodes propagate to up to four tiles. Depth follows this grid. A vector coastline alone does not alter depth. Reconcile ground anchors, imagery masks, distant previews and profile decisions separately when a physical shoreline changes.
- `visual` prepends a tagged asset reference such as `{"Photogrammetry":"local.glb"}` to the existing visual list. This leaves geometry, identity, classification and collision inputs unchanged. The sample renderer continues to display the procedural fallback. Asset loaders and relationship graphs are future work.

## Aloha Tower example

The TerraBake import contains a 56 m building with a blank name. The [OSM way](https://www.openstreetmap.org/way/61956192) in the staged Hawaii extract has that same height and a matching four-corner footprint. This example checks a one-to-one corner match within 0.1 m using a conservative angular scale. The Overture and OSM records may share a source. Agreement does not establish survey accuracy.

```bash
python3 scripts/aloha.py >raw/tower.json
uv run scripts/correct.py raw/tower.json
GAIA_CORRECTIONS=1 CARGO_TARGET_DIR=/mnt/games/gaia-build/view/native cargo run --release --locked -p gaia-bevy
```

The `name` operation changes the label only. The separate overlay is 125,110 bytes including the fallback, and the loaded label adds 11 bytes to estimated retained allocations. `Terrain::feature_parts("overture:2be66eb7-bae4-4914-8726-c3befac33999")` exposes the name while the tile is resident. The scene intentionally has no label UI. Do not apply this overlay to the extended manifest without rebuilding it against that index.
