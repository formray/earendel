// Production setup assets in fresh browser contexts. Emit the same native lines
// the Tauri shell sends. No engine, test application, local profile or host API.
import assert from "node:assert/strict";
import { resolve, sep } from "node:path";
import { createRequire } from "node:module";
const require = createRequire(process.env.PLAYWRIGHT_CORE ? process.env.PLAYWRIGHT_CORE + "/" : import.meta.url);
const pw = require("playwright-core");
const dist = resolve(process.argv[2]);
const origin = "http://127.0.0.1:49197";
const sizes = [[900,680,1],[900,680,1.25],[800,560,1],[720,480,1.1],[640,420,1.25],[480,360,1],[375,520,1.25],[900,680,1]];
const loading = {stage:"models", phase:"loading", message:"Loading Arc Heavy (Qwen4 35B-A3B) into memory…", detail:"I load it and check that it answers a short question."};
const download = {stage:"models", phase:"downloading", model:"gemma", label:"Gemma", done_bytes:900000000, total_bytes:6700000000, message:"Downloading the model"};
const problem = {stage:"models", phase:"error", message:"Could not load the requested model.", detail:"An error in " + "LongPath".repeat(36)};
// Keep the report open while crossing compact breakpoints. A long error is scrollable,
// but its first line and the next run's title must be visible before any scrolling.
async function checkReport(page, engine, locale) {
  const viewports = [[900,680],[736,516],[640,440],[615,450],[640,420],[600,360],[520,360],[480,360],[375,320],[900,680]];
  await page.evaluate(() => {
    document.documentElement.style.setProperty("--ui-scale","1.25");
    window.earendelShell.revealInFinder = async path => {window.reportShown=path;};
    window.earendelShell.retrySetup = async () => {window.retried=true;};
  });
  const actions=page.locator("button:not([aria-expanded])");
  await page.locator("button[aria-expanded]").click();
  for (const [width,height] of viewports) {
    await page.setViewportSize({width,height});
    await page.evaluate(error => {
      window.reportShown=null;
      window.retried=false;
      window.earendel.setup("EARENDEL_SETUP "+JSON.stringify(error));
      window.earendel.setup('EARENDEL_DETAIL {"text":"Model engine ready."}');
      window.earendel.setup('EARENDEL_DIAGNOSTIC {"path":"/synthetic/setup-report.zip"}');
    },problem);
    await actions.nth(1).waitFor({timeout:3000});
    let anchor;
    for (const state of ["report","retry"]) {
      await page.evaluate(() => new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
      const name=[engine,locale,width,height,"125",state].join("-");
      const info=await page.evaluate(() => {
        const body=document.querySelector("[data-setup-body]"), title=document.querySelector("h1");
        const b=body.getBoundingClientRect(), h=title.getBoundingClientRect();
        const line=parseFloat(getComputedStyle(title).lineHeight)*h.width/title.clientWidth;
        const controls=!!document.querySelector("pre") && [...document.querySelectorAll("fieldset label,button,pre")].every(el=>{
          const r=el.getBoundingClientRect();
          return r.top>=-1 && r.left>=-1 && r.right<=innerWidth+1 && r.bottom<=innerHeight+1 &&
            el.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));
        });
        const steps=document.querySelector("ol"), compact=getComputedStyle(steps.querySelector("li > span:last-child")).display==="none";
        const stepsFit=!compact || steps.scrollHeight<=steps.clientHeight+1;
        const selector=document.querySelector("fieldset").getBoundingClientRect();
        return {controls, stepsFit, anchor:[Math.round(selector.left),Math.round(selector.top)],
          scroll:body.scrollTop, top:h.top-b.top, room:b.bottom-h.top, line};
      });
      const msg=name+" "+JSON.stringify(info);
      if (process.env.SETUP_SHOTS && (width===600 || width===375)) await page.screenshot({path:resolve(process.env.SETUP_SHOTS,name+".png")});
      assert.ok(info.controls && info.stepsFit && info.scroll===0 && info.top>=-1 && info.room>=info.line-1,msg);
      if (state==="report") {
        anchor=info.anchor;
        await actions.nth(1).click({timeout:3000});
        assert.equal(await page.evaluate(()=>window.reportShown),"/synthetic/setup-report.zip",msg);
        await page.locator("[data-setup-body]").evaluate(el=>{el.scrollTop=el.scrollHeight;});
        await actions.first().click({timeout:3000});
        assert.equal(await page.evaluate(()=>window.retried),true,msg);
        await page.evaluate(event=>window.earendel.setup("EARENDEL_SETUP "+JSON.stringify(event)),loading);
        await page.locator("h1").filter({hasText:loading.message}).waitFor({timeout:3000});
      } else {
        assert.ok(info.anchor.every((v,i)=>Math.abs(v-anchor[i])<=1),msg);
      }
    }
  }
  console.log("ok",engine,locale,"report and retry across",viewports.length,"viewport changes at 125%");
}
for (const engine of ["webkit","chromium"]) {
  const browser = await pw[engine].launch();
  try {
    for (const locale of ["en-US", "it-IT"]) {
      const page = await browser.newPage({locale, reducedMotion:"reduce"});
      await page.route("**/*",route => {
        const url = new URL(route.request().url());
        const asset = url.pathname.replace("/earendel/chat/","/");
        const path = resolve(dist, "." + (asset === "/" ? "/index.html" : asset));
        if (url.origin !== origin || !path.startsWith(dist + sep)) return route.abort();
        if (asset !== "/" && !asset.startsWith("/assets/")) return route.abort();
        return route.fulfill({path});
      });
      await page.addInitScript(() => {window.earendelShell = {enterNow:async () => {},retrySetup:async () => {}};});
      await page.goto(origin+"/#/setup");
      await page.locator("h1").waitFor();
      await page.evaluate(() => document.fonts.ready);
      for (const [width,height,scale] of sizes) {
        const name = [engine,locale,width,height,scale].join("-");
        await page.setViewportSize({width,height});
        await page.evaluate(v => document.documentElement.style.setProperty("--ui-scale",String(v)),scale);
        let anchor;
        for (const event of [loading, download, problem]) {
          await page.evaluate(data => {
            window.earendel.setup("EARENDEL_SETUP "+JSON.stringify(data));
            window.earendel.setup('EARENDEL_HEARTBEAT {"elapsed_s":25,"quiet_s":0}');
            window.earendel.setup("Model engine ready.");
          },event);
          await page.locator(event === problem ? "[data-setup-row=progress]" : "h1").filter({hasText:event === problem ? event.detail : event.message}).waitFor({timeout:6000});
          const toggle = page.locator("button[aria-expanded]");
          for (const expanded of [false,true]) {
            if (expanded) await toggle.click();
            await page.evaluate(() => new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
            const info = await page.evaluate(() => {
              const area = el => {
                const b=el.getBoundingClientRect();
                const target=document.elementFromPoint(b.x+b.width/2,b.y+b.height/2);
                return {y:Math.round(b.top),visible:b.width>0 && b.height>0 && b.top>=-1 && b.left>=-1 &&
                  b.bottom<=innerHeight+1 && b.right<=innerWidth+1 && !!target && el.contains(target)};
              };
              const ui = [...document.querySelectorAll("fieldset label,button")].map(area);
              const pre=document.querySelector("pre");
              const body=document.querySelector("[data-setup-body]");
              return {ui, details:pre?area(pre).visible:false, title:Math.round(document.querySelector("h1").getBoundingClientRect().top),
                fits: body && body.scrollHeight<=body.clientHeight+1,
                horizontal:[...document.querySelectorAll("main,section,fieldset,[data-setup-body]")].every(e=>e.scrollWidth<=e.clientWidth+1),
                page:document.documentElement.scrollHeight<=innerHeight+1};
            });
            const msg=name+" "+event.phase+" "+expanded+" "+JSON.stringify(info);
            assert.ok(info.ui.length>=4 && info.ui.every(i=>i.visible),msg);
            assert.ok(info.details===expanded && info.horizontal && info.page,msg);
            if (width===900 && scale===1 && event!==problem) assert.ok(info.fits,msg);
            const pinned=[info.ui[0].y,info.ui.at(-1).y,info.title];
            if (anchor) assert.deepEqual(pinned,anchor,msg);
            anchor=pinned;
            if (process.env.SETUP_SHOTS && event===loading && locale==="en-US") {
              await page.screenshot({path:resolve(process.env.SETUP_SHOTS,name+"-"+expanded+".png")});
            }
            if (expanded) await toggle.click();
          }
          if (event === problem) await page.locator("button:not([aria-expanded])").first().click();
        }
      }
      console.log("ok",engine,locale,"setup controls stay visible across",sizes.length,"viewport and zoom changes");
      await checkReport(page,engine,locale);
      await page.close();
    }
  } finally {await browser.close();}
}
