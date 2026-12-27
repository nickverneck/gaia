import assert from "node:assert/strict";
import { test } from "node:test";
import { readFile } from "node:fs/promises";
import { gunzipSync, gzipSync } from "node:zlib";
import { inflate } from "../crates/gaia-bevy/src/inflate.js";

const limit = 32 * 1024 * 1024;

test("a borrowed WASM input is copied before the first await", async () => {
  const expected = Buffer.from("terrain".repeat(50000));
  const packed = gzipSync(expected);
  const result = inflate(packed, limit);
  packed.fill(0);
  assert.deepEqual(Buffer.from(await result), expected);
});

test("corrupted, truncated and oversized content cannot yield a valid tile", async () => {
  const packed = gzipSync("coastal data");
  const corrupt = Buffer.from(packed);
  corrupt[corrupt.length - 8] ^= 1;
  await assert.rejects(inflate(corrupt, limit));
  await assert.rejects(inflate(packed.subarray(0, 10), limit));
  await assert.rejects(inflate(packed, 5), /Oversized/);
  packed.writeUInt32LE(1, packed.length - 4);
  await assert.rejects(inflate(packed, limit));
});

test("large valid leaves are delegated to the bounded Rust decoder", async () => {
  assert.equal(await inflate(gzipSync(Buffer.alloc(2 * 1024 * 1024 + 1)), limit), null);
});

for (const dir of process.argv.slice(2)) {
  test("check primary and fallback gzip streams in " + dir, async () => {
    const world = JSON.parse(await readFile(dir + "/index.json", "utf8"));
    for (const { id } of world.tiles) {
      for (const sub of ["", "fallback/"]) {
        const path = dir + "/" + sub + id + ".json.gz";
        const bytes = await readFile(path);
        assert.deepEqual(Buffer.from(await inflate(bytes, limit)), gunzipSync(bytes), path);
      }
    }
  });
}
