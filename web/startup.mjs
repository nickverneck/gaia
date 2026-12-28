// Measure navigation through full leaf and optional readiness, then a dense coastal jump.
import { chromium } from "playwright";
import assert from "node:assert/strict";

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium",
  headless: false,
  args: ["--enable-gpu", "--use-angle=gl", "--ignore-gpu-blocklist"],
});
try {
  const page = await browser.newPage({ viewport: { width: 1180, height: 780 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("response", (r) => {
    if (r.status() >= 400) errors.push(r.url());
  });
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });
  page.setDefaultTimeout(90000);
  await page.addInitScript((disable) => {
    if (disable) Object.defineProperty(globalThis, "DecompressionStream", { value: undefined });
    performance.setResourceTimingBufferSize(2048);
    window.samples = [];
    const sample = () => {
      if (window.gaiaStream) {
        samples.push({ ms: performance.now(), ...gaiaStream, idle: gaiaIdle, here: gaiaStatus });
      }
      requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  }, !!process.env.GAIA_RUST_GZIP);
  for (const cache of ["cold", "warm"]) {
    await page.goto(process.env.GAIA_URL || "http://127.0.0.1:8086/");
    for (const [stage, lat] of [
      ["start", "21.28220"],
      ["waikiki", "21.26600"],
    ]) {
      if (stage === "waikiki") {
        await page.evaluate(() => {
          samples.length = 0;
          window.jump = { start: performance.now(), loads: gaiaStream.loads };
          gaiaKeys.Digit3 = true;
        });
        await page.waitForFunction(() => gaiaStatus.includes("21.26600"));
        await page.evaluate(() => {
          gaiaKeys.Digit3 = false;
        });
      }
      await page.waitForFunction((lat) => {
        const s = samples.at(-1);
        return (
          s?.idle &&
          s.here.includes(lat) &&
          /64 tiles/.test(s.here) &&
          s.loads > (window.jump?.loads || 0)
        );
      }, lat);
      const result = await page.evaluate(() => {
        const start = window.jump?.start || 0,
          base = window.jump?.loads || 0;
        const end = samples.at(-1);
        const files = performance
          .getEntriesByType("resource")
          .filter((r) => r.startTime >= start && r.name.includes("/world/"));
        const tiles = files.filter((r) => /\/world\/[^/]+\.json\.gz$/.test(r.name));
        const ends = (pattern) => {
          const hit = files.filter((r) => pattern.test(r.name));
          return [hit.length, Math.round(Math.max(...hit.map((r) => r.responseEnd)) - start)];
        };
        const frames = samples.slice(1).map((s, i) => s.ms - samples[i].ms);
        const percentile = (items, p) =>
          items.sort((a, b) => a - b)[Math.ceil(items.length * p) - 1];
        const elapsed = (s) => Math.round(s.ms - start);
        const full = samples.find((s) => s.loads === end.loads && !s.pendingTerrain);
        const sum = (key) => samples.reduce((s, x) => s + x[key], 0);
        const max = (key) => Math.max(...samples.map((s) => s[key]));
        const gl = document.querySelector("canvas").getContext("webgl2");
        const renderer = gl.getParameter(
          gl.getExtension("WEBGL_debug_renderer_info").UNMASKED_RENDERER_WEBGL,
        );
        return {
          renderer,
          parents: ends(/\/parents\//),
          detail: ends(/\/imagery\//),
          detailsReady: elapsed(samples.find((s) => s.loads === end.loads && !s.pendingDetail)),
          decodeMs: sum("decodeMs"),
          meshMs: sum("meshMs"),
          largestDecodeMs: max("largestDecodeMs"),
          peakQueue: max("pendingTerrain"),
          firstStatus: elapsed(samples[0]),
          firstLeaf: elapsed(samples.find((s) => s.loads > base)),
          leavesReady: elapsed(full),
          ready: elapsed(end),
          frames: frames.length,
          p95: percentile(frames, 0.95),
          max: Math.max(...frames),
          over50: frames.filter((n) => n > 50).length,
          fetchMedian: percentile(
            tiles.map((t) => t.duration),
            0.5,
          ),
          requests: tiles.length,
          loads: end.loads - base,
          photos: end.photos,
          failures: end.detailFailures,
          depth: end.depth,
          status: end.here,
          cpuPayload: end.cpuPayload,
          gpuPayload: end.gpuPayload,
          batches: end.batches,
          wasmBytes: gaiaMemoryBytes(),
        };
      });
      if (process.env.GAIA_TRACE && stage === "start")
        console.error(
          cache,
          await page.evaluate(() =>
            samples.slice(0, 12).map((s, i) => ({
              ms: Math.round(s.ms),
              gap: i ? Math.round(s.ms - samples[i - 1].ms) : 0,
              loads: s.loads,
              photos: s.photos,
              decode: s.decodeMs,
              mesh: s.meshMs,
              triangles: s.here.match(/(\d+) triangles/)[1],
            })),
          ),
        );
      console.log(JSON.stringify({ cache, stage, ...result }));
      assert.equal(result.failures, 0);
      assert.equal(result.photos, stage === "start" ? 59 : 60);
      assert.equal(result.loads, stage === "start" ? 64 : 42);
      assert.equal(result.requests, result.loads);
      assert(!/swiftshader|llvmpipe/i.test(result.renderer));
    }
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
