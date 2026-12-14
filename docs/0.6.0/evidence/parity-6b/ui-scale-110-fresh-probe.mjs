// A new person on a fresh host: the page opens at 110 %, ⌘0's help says 110 %, and a chosen 100 % stays.
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const pw = require(process.env.HOME + "/.npm/_npx/dea9475797100b20/node_modules/playwright-core");
const [outDir, token] = process.argv.slice(2);
const pref = () => fetch("http://127.0.0.1:47412/earendel/chat/v1/preferences", { headers: { Authorization: `Bearer ${token}` } }).then((r) => r.json());
for (const engine of ["webkit", "chromium"]) {
  const b = await pw[engine].launch();
  const p = await b.newPage({ viewport: { width: 1024, height: 768 } });
  await p.goto("http://localhost:5183/", { waitUntil: "load" });
  await p.waitForTimeout(2500);
  const skip = p.getByRole("button", { name: "Skip", exact: true });
  if (await skip.count()) {
    const intro = await p.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--ui-scale").trim());
    console.log(engine, `introduction shown first, at --ui-scale ${intro}`);
    await p.screenshot({ path: `${outDir}/fresh-110-intro-${engine}.png` });
    await skip.click();
  }
  await p.waitForSelector("#root [aria-haspopup='menu']", { timeout: 20000 });
  await p.waitForTimeout(1000);
  const scale = await p.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--ui-scale").trim());
  const fill = await p.evaluate(() => ({ root: document.getElementById("root").getBoundingClientRect().bottom, win: innerHeight }));
  await p.getByRole("button", { name: /^Settings/ }).first().click();
  await p.waitForSelector("[role=dialog]");
  const nav = p.locator("nav[aria-label='Settings']");
  await nav.getByRole("button", { name: "Appearance", exact: true }).click();
  await nav.locator("button.text-\\[12\\.5px\\]", { hasText: /^Text$/ }).first().click();
  const shown = await p.getByRole("combobox", { name: "Interface scale" }).textContent();
  const help = await p.locator("[data-setting='interfaceScale']").textContent();
  console.log(engine, `fresh: --ui-scale ${scale}, Settings shows «${shown.trim()}», #root ends at ${Math.round(fill.root)} of ${fill.win}, help mentions 110: ${/⌘0[^.]*110/.test(help)}`);
  await p.screenshot({ path: `${outDir}/fresh-110-${engine}.png` });
  if (engine === "webkit") {
    // A chosen 100 % reaches the host and stays after a reload.
    await p.getByRole("combobox", { name: "Interface scale" }).click();
    await p.getByRole("option", { name: "100 %", exact: true }).click();
    await p.waitForTimeout(500);
    const host = (await pref()).EarendelInterfaceScale;
    await p.reload({ waitUntil: "load" });
    await p.waitForSelector("#root [aria-haspopup='menu']", { timeout: 20000 });
    await p.waitForTimeout(1000);
    const again = await p.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--ui-scale").trim());
    console.log(engine, `chose 100 %: host keeps ${host}, after a reload --ui-scale ${again}`);
    // Back to the default for the other engine's fresh look.
    await p.getByRole("button", { name: /^Settings/ }).first().click();
    await p.waitForSelector("[role=dialog]");
    await nav.getByRole("button", { name: "Appearance", exact: true }).click();
    await nav.locator("button.text-\\[12\\.5px\\]", { hasText: /^Text$/ }).first().click();
    await p.getByRole("combobox", { name: "Interface scale" }).click();
    await p.getByRole("option", { name: "110 %", exact: true }).click();
    await p.waitForTimeout(500);
    console.log(engine, `back to 110 %: host keeps ${(await pref()).EarendelInterfaceScale}`);
  }
  await b.close();
}
