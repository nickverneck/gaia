// Hold optional layers until the complete physical working set is available.
import {chromium} from "playwright";
import assert from "node:assert/strict";
const hardware=!!process.env.GAIA_HARDWARE;
const browser=await chromium.launch({
  executablePath:process.env.CHROMIUM || "/usr/bin/chromium",
  headless:!hardware,
  args:hardware?["--enable-gpu","--use-angle=gl","--ignore-gpu-blocklist"]:["--use-angle=swiftshader","--enable-unsafe-swiftshader"]
});
const page=await browser.newPage({viewport:{width:1180,height:780}});
const errors=[];
page.on("pageerror",e=>errors.push(String(e)));
page.on("console",m=>{if(m.type()==="error") errors.push(m.text())});
page.setDefaultTimeout(120000);
const url=new URL(process.env.GAIA_URL||"http://127.0.0.1:8086/");
url.searchParams.set("compressed","0");
const photos=Promise.withResolvers();
const masks=Promise.withResolvers();
const paths=[];
let failPhoto,failMask;
try {
  await page.route("**/world/imagery/*",async route=>{
    const path=route.request().url();
    paths.push(path);
    if(path.endsWith(".jpg")) failPhoto??=path;
    if(path.endsWith(".ndvi.raw")) failMask??=path;
    await (path.endsWith(".jpg")?photos:masks).promise;
    if(path===failPhoto || path===failMask)
      return route.fulfill({status:200,body:"bad data"});
    return route.continue();
  });
  await page.goto(url.href);
  await page.waitForFunction(()=>window.gaiaStatus);
  if(process.env.GAIA_BASELINE){
    await page.waitForTimeout(8000);
  }else{
    await page.waitForFunction(()=>/64 tiles/.test(gaiaStatus)&&gaiaStatus.includes("depth 44.6 m"));
  }
  const snapshot=()=>page.evaluate(()=>({ms:Math.round(performance.now()),status:gaiaStatus,idle:gaiaIdle,stats:window.gaiaStream}));
  const held=await snapshot();
  console.log("blocked",paths.length,held);
  assert(paths.length>0 && !held.idle);
  masks.resolve();
  if(!process.env.GAIA_BASELINE){
    assert(Number.isFinite(held.stats.depth));
    assert.equal(paths.filter(p=>p.endsWith(".jpg")).length,2);
    assert.equal(paths.filter(p=>p.endsWith(".ndvi.raw")).length,2);
    // The stock camera has 59 eligible tiles for each layer.
    await page.waitForFunction(()=>gaiaStream.pendingDetail===59);
    const trees=await snapshot();
    console.log("masks only",paths.length,trees);
    assert.equal(trees.stats.photos,0);
    assert.equal(trees.stats.detailFailures,1);
    assert.equal(trees.stats.depth,held.stats.depth);
    assert(!trees.idle);
  }
  photos.resolve();
  await page.waitForFunction(()=>window.gaiaIdle && /64 tiles/.test(gaiaStatus));
  const ready=await snapshot();
  console.log("complete",paths.length,ready);
  if(!process.env.GAIA_BASELINE){
    assert.equal(held.stats.pendingTerrain,0);
    assert.equal(held.stats.photos,0);
    assert(held.stats.pendingDetail>0);
    assert.equal(ready.stats.photos,58);
    assert.equal(ready.stats.detailFailures,2);
    assert.equal(ready.stats.loads,64);
    assert.equal(ready.stats.depth,held.stats.depth);
    assert.equal(ready.stats.pendingDetail,0);
    await page.keyboard.down("l");
    await page.waitForFunction(()=>gaiaStatus.includes("LOD"));
    await page.keyboard.up("l");
    await page.waitForFunction(()=>!gaiaStatus.includes("LOD") && gaiaIdle);
    assert.deepEqual((await snapshot()).stats,ready.stats);
  }
  assert.equal(new Set(paths).size,paths.length);
  assert.deepEqual(errors,[]);
}finally{
  photos.resolve();
  masks.resolve();
  await browser.close();
}
