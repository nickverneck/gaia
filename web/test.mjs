import { chromium } from "playwright";
import { mkdir, writeFile } from "node:fs/promises";
import assert from "node:assert/strict";

const url = new URL(process.env.GAIA_URL || "http://127.0.0.1:8086/");
url.searchParams.set("iwer", "");
url.searchParams.set("scale", "0.35");
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium",
  headless: !process.env.GAIA_HARDWARE,
  args:process.env.GAIA_HARDWARE?["--enable-gpu","--use-angle=gl","--ignore-gpu-blocklist"]: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
});
const page = await browser.newPage({ viewport: { width: 960, height: 640 } });
const errors = [];
page.setDefaultTimeout(90_000);
page.on("pageerror", e => {errors.push(e.message); console.error(e.message);});
page.on("console", m => {
  if (m.type() === "error" || /GL_INVALID|WebGL: INVALID/.test(m.text())) {
    errors.push(m.text());
    console.error(m.text());
  }
});
page.on("response", r => {if (r.status() >= 400) errors.push(r.url());});
const dir = new URL("artifacts/",import.meta.url);
await mkdir(dir,{recursive:true});
try {
  // Inject one corrupt primary and require a successful terrain-only retry.
  let corrupted, recovered = false;
  await page.route("**/world/*.json.gz", route => {
    corrupted=route.request().url().split("/").pop();
    return route.fulfill({status:200,body:"invalid tile"});
  }, {times:1});
  page.on("response", response => {
    if(response.ok() && response.url().endsWith("/fallback/"+corrupted)) recovered=true;
  });
  await page.goto(url.href);
  await page.waitForFunction(() => /[1-9]\d* tiles/.test(window.gaiaStatus) && report.modes["immersive-vr"]);
  await page.waitForFunction(() => window.gaiaIdle);
  assert(recovered, "Missing fallback terrain request");
  await page.waitForTimeout(500);
  console.log(await page.evaluate(() => gaiaStatus));
  await page.screenshot({path:dir.pathname+"browser.png"});
  const start = async () => {
    await page.click("#enter");
    await page.waitForFunction(() => report.running && report.frames >= 5 && report.views === 2);
  };
  const stop = async () => {
    await page.evaluate(() => document.querySelector("#exit").click());
    await page.waitForFunction(() => !report.running);
  };
  await start();
  await page.screenshot({path:dir.pathname+"stereo.png"});
  const before = await page.evaluate(() => {
    const original = {head:report.head, gps:gaiaStatus};
    xrDevice.position.x += 0.25;
    xrDevice.quaternion.set(0, Math.sin(0.12), 0, Math.cos(0.12));
    for (const controller of Object.values(xrDevice.controllers))
      controller.updateButtonValue("trigger",1);
    xrDevice.controllers.left.updateAxes("thumbstick",0.1,-0.9);
    gaiaKeys.ShiftLeft=true;
    return original;
  });
  await page.waitForFunction(() => report.pressed===2 && report.head.length===7 && report.frames>=15);
  await page.waitForFunction(() => window.gaiaRebases > 0);
  const moved = await page.evaluate(() => {
    gaiaKeys.ShiftLeft=false;
    xrDevice.controllers.left.updateAxes("thumbstick",0,0);
    return {...report,gps:gaiaStatus,rebases:gaiaRebases};
  });
  assert.notDeepEqual(before.head,moved.head);
  assert.notEqual(before.gps.split("m ")[0],moved.gps.split("m ")[0]);
  const [l,r]=moved.eyePoses;
  assert(Math.abs(Math.hypot(...l.slice(0,3).map((v,i)=>v-r[i]))-0.064)<0.001);
  assert.deepEqual(moved.errors,[]);
  await writeFile(new URL("iwer.json",dir),JSON.stringify(moved,null,2));
  await stop();
  await start();
  await stop();
  assert.deepEqual(errors,[]);
  console.log("Two stereo sessions, head motion, both triggers, movement and rebase passed",moved.gps);
} finally {
  await browser.close();
}
