import {chromium} from "playwright";
import assert from "node:assert/strict";
import {mkdir} from "node:fs/promises";

const browser = await chromium.launch({
  executablePath:process.env.CHROMIUM || "/usr/bin/chromium",
  headless: !process.env.GAIA_HARDWARE,
  args:process.env.GAIA_HARDWARE?["--enable-gpu","--use-angle=gl","--ignore-gpu-blocklist"]:["--use-angle=swiftshader","--enable-unsafe-swiftshader"],
});
const dir = new URL("artifacts/", import.meta.url);
await mkdir(dir, {recursive:true});
try {
  const page = await browser.newPage({viewport:{width:1180,height:780}});
  const errors = [];
  page.on("console",m=>{if(m.type()==="error"||/GL_INVALID|WebGL: INVALID/.test(m.text())) errors.push(m.text());});
  page.on("pageerror", e => errors.push(String(e)));
  page.on("response", r => {if(r.status()>=400)errors.push(r.url());});
  page.setDefaultTimeout(120000);
  await page.goto(process.env.GAIA_URL || "http://127.0.0.1:8086/");
  const stops=[["1","21.28220","standard"],["3","21.26600","waikiki"],["2","21.29300","harbor"],["4","21.29015","city"]];
  if(page.url().includes("directory=southeast")) stops.push(["5","21.26100","east"]);
  for (const [key,lat,name] of stops) {
    if(key!=="1") {
      await page.keyboard.down(key);
      await page.waitForFunction(lat=>gaiaStatus.includes(lat) && !gaiaIdle,lat);
      await page.keyboard.up(key);
    }
    await page.waitForFunction(lat=>window.gaiaIdle && gaiaStatus.includes(lat) && /[1-9]\d* tiles/.test(gaiaStatus),lat);
    await page.waitForTimeout(1000);
    console.log(await page.evaluate(()=>gaiaStatus));
    await page.screenshot({path:dir.pathname+name+".png"});
  }
  assert.deepEqual(errors,[]);
} finally {
  await browser.close();
}
