import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const pw = require(process.env.HOME + "/.npm/_npx/dea9475797100b20/node_modules/playwright-core");
const NOWRAP = "[data-radix-popper-content-wrapper],[data-radix-popper-content-wrapper]>*{zoom:1 !important}";
const r1 = (x) => Math.round(x);
const outDir = process.argv[2];
for (const engine of (process.argv[3] ?? "webkit,chromium").split(",")) {
  const b = await pw[engine].launch();
  const p = await b.newPage({ viewport: { width: 1024, height: 768 } });
  await p.goto("http://localhost:5182/", { waitUntil: "load" });
  await p.waitForSelector("#root [aria-haspopup='menu']", { timeout: 15000 });
  const hide = p.getByRole("button", { name: /^Hide the panel/ });
  if (await hide.count()) await hide.first().click();
  for (const [w, h] of [[1024, 768], [800, 600]]) {
    await p.setViewportSize({ width: w, height: h });
    for (const scale of ["1", "1.1", "1.25"]) {
      for (const wrap of [true, false]) {
        await p.evaluate(([scale, css]) => {
          document.documentElement.style.setProperty("--ui-scale", scale);
          let st = document.getElementById("probe");
          if (!st) { st = document.createElement("style"); st.id = "probe"; document.head.append(st); }
          st.textContent = css;
        }, [scale, wrap ? "" : NOWRAP]);
        await p.waitForTimeout(150);
        const out = [];
        const seen = new Set();
        for (const t of await p.$$("[aria-haspopup='menu']")) {
          if (!(await t.isVisible())) continue;
          const name = await t.evaluate((e) => e.getAttribute("aria-label") || e.textContent.trim().slice(0, 20));
          const key = name.split(":")[0];
          if (!/^(Arrange the list|Chat actions|Add|Project|Model|Reasoning)$/.test(key) || seen.has(key)) continue;
          seen.add(key);
          if (!(await t.click({ timeout: 3000 }).then(() => true, () => false))) {
            out.push(`${name}: NOT CLICKABLE (covered)`);
            await p.keyboard.press("Escape");
            await p.keyboard.press("Escape");
            continue;
          }
          const m =await p.waitForSelector("[role=menu]", { timeout: 2000 }).catch(() => null);
          if (!m) { out.push(`${name}: no menu`); continue; }
          await p.waitForTimeout(250);
          const tr = await t.boundingBox();
          const mr = await m.boundingBox();
          const overlap = !(mr.y >= tr.y + tr.height - 1 || mr.y + mr.height <= tr.y + 1);
          const inside = mr.x >= -1 && mr.y >= -1 && mr.x + mr.width <= w + 1 && mr.y + mr.height <= h + 1;
          out.push(`${name}: btn y${r1(tr.y)}-${r1(tr.y + tr.height)} x${r1(tr.x)}, menu y${r1(mr.y)}-${r1(mr.y + mr.height)} x${r1(mr.x)} ${overlap ? "COVERS-BUTTON" : "ok"}${inside ? "" : " OUTSIDE"}`);
          await p.keyboard.press("Escape");
          await p.waitForSelector("[role=menu]", { state: "detached", timeout: 2000 }).catch(() => null);
        }
        console.log(`${engine} ${w}x${h} scale ${scale} wrapper ${wrap ? "on " : "off"} | ${out.join(" | ")}`);
      }
    }
  }
  await p.evaluate(() => (document.getElementById("probe").textContent = ""));
  for (const [w, h] of [[1024, 768], [800, 600]]) {
    await p.setViewportSize({ width: w, height: h });
    for (const scale of ["1", "1.1", "1.25"]) {
      await p.evaluate((s) => document.documentElement.style.setProperty("--ui-scale", s), scale);
      await p.getByRole("button", { name: /^Settings/ }).first().click();
      const d = await p.waitForSelector("[role=dialog]", { timeout: 3000 });
      await p.waitForTimeout(300);
      const r = await d.boundingBox();
      const want = Math.min(760 * Number(scale), 0.92 * h);
      const ok = r.y >= 0 && r.y + r.height <= h && Math.abs(r.height - want) < 2;
      console.log(`${engine} settings ${w}x${h} scale ${scale}: dialog at ${r1(r.x)},${r1(r.y)} ${r1(r.width)}x${r1(r.height)} (expected height ${r1(want)}) ${ok ? "ok" : "CHECK"}`);
      if (scale === "1.25" && w === 800) await p.screenshot({ path: `${outDir}/settings-${engine}-125.png` });
      await p.keyboard.press("Escape");
      await p.waitForSelector("[role=dialog]", { state: "detached", timeout: 3000 }).catch(() => null);
    }
  }
  await b.close();
}
