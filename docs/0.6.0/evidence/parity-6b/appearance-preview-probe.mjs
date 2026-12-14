// Live check of the Appearance preview: on which pages, pinned, inert, and following light/dark and the scale.
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const pw = require(process.env.HOME + "/.npm/_npx/dea9475797100b20/node_modules/playwright-core");
const outDir = process.argv[2];
const PAGES = ["Theme and color", "Text", "Code", "Density", "Chat", "Motion", "Window"];
const r = (x) => Math.round(x);

for (const engine of (process.argv[3] ?? "webkit,chromium").split(",")) {
  const b = await pw[engine].launch();
  const p = await b.newPage({ viewport: { width: 1024, height: 768 } });
  await p.goto("http://localhost:5182/", { waitUntil: "load" });
  await p.waitForSelector("#root [aria-haspopup='menu']", { timeout: 15000 });
  const hide = p.getByRole("button", { name: /^Hide the panel/ });
  if (await hide.count()) await hide.first().click();
  await p.getByRole("button", { name: /^Settings/ }).first().click();
  await p.waitForSelector("[role=dialog]");
  const nav = p.locator("nav[aria-label='Settings']");
  await nav.getByRole("button", { name: "Appearance", exact: true }).click();
  const sub = (name) => nav.locator("button.text-\\[12\\.5px\\]", { hasText: new RegExp(`^${name}$`) }).first();
  const img = () => p.getByRole("img", { name: "Example of a message from Arc with code" });

  // Which pages show it.
  const on = [];
  for (const page of PAGES) {
    await sub(page).click();
    await p.waitForTimeout(150);
    on.push(`${page}:${(await img().count()) ? "yes" : "no"}`);
  }
  console.log(engine, "preview on", on.join(" "));

  // Pinned: scroll the Chat page (the longest), the preview stays where it was.
  await p.setViewportSize({ width: 800, height: 600 });
  await sub("Chat").click();
  await p.waitForTimeout(150);
  const before = (await img().boundingBox()).y;
  await p.locator("[role=dialog] section.overflow-y-auto").evaluate((el) => el.scrollBy(0, 400));
  await p.waitForTimeout(150);
  const after = (await img().boundingBox()).y;
  const scrolled = await p.locator("[role=dialog] section.overflow-y-auto").evaluate((el) => el.scrollTop);
  console.log(engine, `pinned (800x600): preview y ${r(before)} -> ${r(after)} after scrolling ${scrolled} px ${Math.abs(before - after) < 1 && scrolled > 100 ? "ok" : "CHECK"}`);
  await p.screenshot({ path: `${outDir}/preview-${engine}-pinned-800.png` });
  await p.setViewportSize({ width: 1024, height: 768 });

  // Keyboard: Tab through the whole window, focus never enters the preview.
  let inside = 0;
  for (let i = 0; i < 60; i++) {
    await p.keyboard.press("Tab");
    if (await p.evaluate(() => !!document.activeElement?.closest("[data-setting='appearancePreview']"))) inside++;
  }
  console.log(engine, `focus inside the preview after 60 Tabs: ${inside} ${inside ? "FAIL" : "ok"}`);

  // Light/dark and scale, through the controls, the preview's colour and size change at once.
  const look = async () => img().evaluate((el) => ({ bg: getComputedStyle(el).backgroundColor, ink: getComputedStyle(el).color, h: el.getBoundingClientRect().height }));
  for (const scale of ["100 %", "110 %", "125 %"]) {
    await sub("Text").click();
    await p.getByRole("combobox", { name: "Interface scale" }).click();
    await p.getByRole("option", { name: scale, exact: true }).click();
    await p.waitForTimeout(200);
    for (const mode of ["Light", "Dark"]) {
      await sub("Theme and color").click();
      await p.getByRole("radio", { name: mode, exact: true }).first().click().catch(async () => p.getByRole("button", { name: mode, exact: true }).first().click());
      await p.waitForTimeout(250);
      const l = await look();
      console.log(engine, `scale ${scale} ${mode}: preview bg ${l.bg} text ${l.ink} height ${r(l.h)}`);
      await p.screenshot({ path: `${outDir}/preview-${engine}-${scale.replace(" %", "")}-${mode.toLowerCase()}.png` });
    }
  }
  // Back to 100 % and Light.
  await sub("Text").click();
  await p.getByRole("combobox", { name: "Interface scale" }).click();
  await p.getByRole("option", { name: "100 %", exact: true }).click();
  await sub("Theme and color").click();
  await p.getByRole("radio", { name: "Light", exact: true }).first().click().catch(async () => p.getByRole("button", { name: "Light", exact: true }).first().click());
  await b.close();
}
