// Compare isolated height arrays. Run from Gaia with a trusted, pinned local Velia checkout.
// Upstream JS is loaded only in this offline comparison, never bundled into Gaia.
import {execFileSync} from "node:child_process";
import {mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {gzipSync, gunzipSync} from "node:zlib";
import assert from "node:assert/strict";

const [, script, checkout, path = "assets/world/fallback", mode] = process.argv;
assert(checkout, "usage: node scripts/velia-bench.mjs /path/to/velia [fallback directory]");
const commit = "1b529f5b7a6c5092804797aa32bbb6479c4b72bf";
assert.equal(execFileSync("git", ["-C", checkout, "rev-parse", "HEAD"], {encoding:"utf8"}).trim(), commit);
const upstream = join(resolve(checkout), "v2/terrain/pack.js");
assert.deepEqual(readFileSync(upstream), execFileSync("git", ["-C", checkout, "show", commit+":v2/terrain/pack.js"]));
const {packHeights, unpack} = await import(pathToFileURL(upstream));
const methods = ["json", "f32", "lsz"];
const stats = (samples) => {
  samples.sort((a,b) => a-b);
  return [0.5, 0.95].map(q => samples[Math.floor(samples.length*q)].toFixed(4));
};

if (mode) {
  // Separate decode processes. Warm up V8, then time one sweep from compressed memory.
  const tiles = readdirSync(path).filter(f => f.endsWith(mode)).sort().map(f => readFileSync(join(path,f)));
  const decode = b => {
    if (mode === "json") return Float32Array.from(JSON.parse(gunzipSync(b)));
    if (mode === "lsz") return Float32Array.from(unpack(b).codes, x => x*0.05-600);
    const bytes = gunzipSync(b);
    return new Float32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength/4);
  };
  for (const tile of tiles) decode(tile);
  const times = tiles.map(tile => {
    const start = performance.now();
    const result = decode(tile);
    const ms = performance.now()-start;
    assert.equal(result.length, 65*65);
    return ms;
  });
  console.log(mode, {bytes:tiles.reduce((n,t)=>n+t.length,0), ms:stats(times), peakKiB:process.resourceUsage().maxRSS});
} else {
  const dir = mkdtempSync(join(tmpdir(), "gaia-velia-"));
  try {
    let maxError = 0;
    const files = readdirSync(path).filter(f=>f.endsWith(".json.gz")).sort();
    assert(files.length);
    for (const f of files) {
      const {cells, heights} = JSON.parse(gunzipSync(readFileSync(join(path,f))));
      assert.equal(cells,64);
      assert.equal(heights.length,65*65);
      assert(heights.every(Number.isFinite));
      const values = Float32Array.from(heights);
      const codes = Uint16Array.from(values, h=>Math.round((h+600)/0.05));
      const packed = packHeights(codes,65,65);
      assert.deepEqual(unpack(packed).codes, codes);
      for (let i=0;i<values.length;i++) maxError=Math.max(maxError,Math.abs(values[i]-(codes[i]*0.05-600)));
      writeFileSync(join(dir,f+".lsz"), packed);
      writeFileSync(join(dir,f+".json"), gzipSync(JSON.stringify(heights)));
      writeFileSync(join(dir,f+".f32"), gzipSync(values));
    }
    console.log({tiles:files.length, maxError});
    for (const method of methods)
      execFileSync(process.execPath,[script,checkout,dir,method],{stdio:"inherit"});
    if (process.env.BROWSER) {
      const {chromium} = await import(new URL("../web/node_modules/playwright/index.mjs",import.meta.url));
      const browser = await chromium.launch({executablePath:process.env.CHROMIUM||"/usr/bin/chromium",
        headless:process.env.BROWSER!=="hardware",
        args:process.env.BROWSER==="hardware"?["--enable-gpu","--use-angle=gl","--ignore-gpu-blocklist"]:
          ["--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
      try {
        const page = await browser.newPage();
        await page.route("http://localhost/**", route => route.request().url().endsWith("pack.js")
          ? route.fulfill({path:upstream,contentType:"text/javascript"})
          : route.fulfill({body:"<!doctype html>",contentType:"text/html"}));
        await page.goto("http://localhost/");
        const input = files.map(f=>readFileSync(join(dir,f+".lsz")).toString("base64"));
        console.log(await page.evaluate(async rows=>{
          const {unpack} = await import("/pack.js");
          const gl = document.createElement("canvas").getContext("webgl2");
          const info = gl.getExtension("WEBGL_debug_renderer_info");
          const renderer = info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : "hidden";
          const buffers = rows.map(s=>Uint8Array.fromBase64(s));
          const decode = () => buffers.map(b=>unpack(b).codes);
          decode();
          const start = performance.now();
          const codes = decode();
          const decodeMs = performance.now()-start;
          gl.pixelStorei(gl.UNPACK_ALIGNMENT,1);
          gl.bindTexture(gl.TEXTURE_2D,gl.createTexture());
          const upload = (tiles,format,pixels,type)=>{
            gl.texImage2D(gl.TEXTURE_2D,0,format,65,65,0,pixels,type,null);
            const t = performance.now();
            for (const tile of tiles) gl.texSubImage2D(gl.TEXTURE_2D,0,0,0,65,65,pixels,type,tile);
            gl.finish();
            if(gl.getError()!==gl.NO_ERROR) throw new Error("WebGL upload failed");
            return performance.now()-t;
          };
          const floats = codes.map(tile=>Float32Array.from(tile,h=>h*0.05-600));
          const run = () => [upload(codes,gl.R16UI,gl.RED_INTEGER,gl.UNSIGNED_SHORT),
            upload(floats,gl.R32F,gl.RED,gl.FLOAT)];
          run();
          return {renderer,decodeMs,uploadMs16and32:[run(),run(),run()]};
        },input));
      } finally { await browser.close(); }
    }
  } finally { rmSync(dir,{recursive:true,force:true}); }
}
