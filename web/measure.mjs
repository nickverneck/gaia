// Run twice in one browser context so the second navigation can revalidate HTTP cache entries.
import {chromium} from "playwright";
import assert from "node:assert/strict";
const browser = await chromium.launch({
  executablePath:process.env.CHROMIUM || "/usr/bin/chromium",
  headless:false,
  args:["--enable-gpu","--use-angle=gl","--ignore-gpu-blocklist","--enable-precise-memory-info"]
});
try {
  const page=await browser.newPage({viewport:{width:1180,height:780}});
  await page.addInitScript(()=>performance.setResourceTimingBufferSize(4096));
  page.setDefaultTimeout(120000);
  const errors=[];
  page.on("pageerror",e=>errors.push(e.message));
  page.on("response",r=>{if(r.status()>=400)errors.push(r.url())});
  page.on("console",m=>{if(m.type()==="error")errors.push(m.text())});
  for(const cache of ["cold","warm"]) {
    await page.goto(process.env.GAIA_URL || "http://127.0.0.1:8086/");
    await page.waitForFunction(()=>window.gaiaIdle && /64 tiles/.test(gaiaStatus));
    console.log(cache,await page.evaluate(async()=>{
      const ready=performance.now(), gl=document.querySelector("canvas").getContext("webgl2");
      const renderer=gl.getParameter(gl.getExtension("WEBGL_debug_renderer_info").UNMASKED_RENDERER_WEBGL);
      const stats=async n=>{
        const frames=[];
        let last=performance.now();
        for(let i=0;i<n+1;i++) {
          await new Promise(requestAnimationFrame);
          const t=performance.now();
          if(i)frames.push(t-last);
          last=t;
        }
        frames.sort((a,b)=>a-b);
        return [.5,.95,.99,1].map(p=>+frames[Math.ceil(p*n)-1].toFixed(2));
      };
      const idle=await stats(100);
      gaiaKeys.KeyD=gaiaKeys.ShiftLeft=true;
      const moving=await stats(180);
      gaiaKeys.KeyD=gaiaKeys.ShiftLeft=false;
      const files=performance.getEntriesByType("resource").filter(r=>r.name.includes("/world/"));
      return {renderer,ready,idle,moving,position:gaiaStatus,files:files.length,
        dds:files.filter(r=>r.name.endsWith(".dds")).length,wasmBytes:window.gaiaMemoryBytes?.(),
        transfer:files.reduce((s,r)=>s+r.transferSize,0),jsHeap:performance.memory.usedJSHeapSize};
    }));
  }
  assert.deepEqual(errors,[]);
} finally {await browser.close()}
