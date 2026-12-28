// Diagnostic run only. Never force completion with gl.finish or query extra GL state.
import { chromium } from "playwright";
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";

function observe() {
  const proto = WebGL2RenderingContext.prototype;
  const shaders = new WeakMap(),
    programs = new WeakMap();
  const trace = (window.pipelineTrace = { frames: [], sources: [], links: [] });
  const next = () => ({ at: performance.now(), calls: {}, count: {}, links: [] });
  let frame = next();
  for (const name of [
    "shaderSource",
    "compileShader",
    "linkProgram",
    "attachShader",
    "getShaderParameter",
    "getProgramParameter",
    "getUniformLocation",
    "getUniformBlockIndex",
    "getActiveUniform",
    "bufferData",
    "bufferSubData",
    "texImage2D",
    "texSubImage2D",
    "compressedTexSubImage2D",
    "useProgram",
    "drawElementsInstanced",
    "drawElements",
    "drawArrays",
  ]) {
    const call = proto[name];
    proto[name] = function (...args) {
      const start = performance.now();
      const result = call.apply(this, args);
      const elapsed = performance.now() - start;
      frame.calls[name] = (frame.calls[name] || 0) + elapsed;
      frame.count[name] = (frame.count[name] || 0) + 1;
      if (name === "shaderSource") {
        shaders.set(args[0], trace.sources.length);
        trace.sources.push({
          at: start,
          length: args[1].length,
          inputs: args[1]
            .split("\n")
            .filter((line) => /^(layout.* )?in /.test(line))
            .slice(0, 10),
        });
      }
      if (name === "attachShader") {
        if (!programs.has(args[0])) programs.set(args[0], []);
        programs.get(args[0]).push(shaders.get(args[1]));
      }
      if (name === "linkProgram") {
        trace.links.push({ at: start, shaders: programs.get(args[0]) });
        frame.links.push(trace.links.length - 1);
      }
      return result;
    };
  }
  const tick = () => {
    frame.gap = performance.now() - frame.at;
    frame.tiles = window.gaiaStream?.loads;
    frame.photos = window.gaiaStream?.photos;
    frame.decode = window.gaiaStream?.decodeMs;
    frame.mesh = window.gaiaStream?.meshMs;
    frame.end = performance.now();
    trace.frames.push(frame);
    frame = next();
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium",
  headless: false,
  args: ["--enable-gpu", "--use-angle=gl", "--ignore-gpu-blocklist"],
});
try {
  const page = await browser.newPage({ viewport: { width: 1180, height: 780 } });
  await page.addInitScript(observe);
  const client = await page.context().newCDPSession(page);
  if (process.env.GAIA_CPU) await client.send("Profiler.enable");
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });
  page.on("response", (r) => {
    if (r.status() >= 400) errors.push(r.url());
  });
  for (const cache of ["cold", "warm"]) {
    if (process.env.GAIA_CPU) await client.send("Profiler.start");
    await page.goto(process.env.GAIA_URL || "http://127.0.0.1:8086/");
    await page.waitForFunction(() => window.gaiaIdle && /64 tiles/.test(gaiaStatus));
    await page.waitForTimeout(300);
    const trace = await page.evaluate(() => window.pipelineTrace);
    if (process.env.GAIA_CPU) {
      const { profile } = await client.send("Profiler.stop");
      await writeFile(process.env.GAIA_CPU + "-" + cache + ".cpuprofile", JSON.stringify(profile));
    }
    const streamLinks = trace.frames.flatMap((frame) => {
      if (frame.tiles === undefined) return [];
      return frame.links.map((i) => {
        const sources = trace.links[i].shaders.map((j) => trace.sources[j]);
        const locations = sources.flatMap((s) =>
          s.inputs.flatMap((line) => {
            const match = line.match(/layout\(location\s*=\s*(\d+)\)/);
            return match ? [Number(match[1])] : [];
          }),
        );
        return {
          tiles: frame.tiles,
          locations,
          lengths: sources.map((s) => s.length),
          frameMs: +frame.gap.toFixed(1),
          statusMs: +(
            (frame.calls.getShaderParameter || 0) + (frame.calls.getProgramParameter || 0)
          ).toFixed(1),
        };
      });
    });
    console.log(
      JSON.stringify({
        cache,
        programs: trace.links.length,
        streamLinks,
        ...(process.env.GAIA_TRACE ? { trace } : {}),
      }),
    );
    if (process.env.GAIA_EXPECT_LINKS)
      assert.equal(streamLinks.length, Number(process.env.GAIA_EXPECT_LINKS));
    assert(trace.links.length > 0);
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
