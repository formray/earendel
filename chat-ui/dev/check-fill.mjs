// The window is filled at every interface scale: #root reaches the bottom of the window and nothing scrolls, in WebKit
// and Chromium, at --ui-scale 1, 1.1 and 1.25 (Giuseppe, 2026-12-04: an empty band under the status bar at 110%).
// And a menu opens beside its button, inside the window, never over it (the same day: at 110% the model menu opened
// over its button and the opening click's release picked «Arc Heavy»; index.css's popper rules prevent it).
// A layout check needs a real browser, which the unit tests (jsdom) do not have.
//   node dev/check-fill.mjs <command that prints a chat URL, e.g. earendel-host chat open>
// The command runs once per engine (a ticket opens one page). Needs playwright-core and its browsers:
// PLAYWRIGHT_CORE=<folder holding node_modules/playwright-core> when it is not installed here. ORIGIN=<url> sends the
// page to another origin serving the same chat (a Vite preview).
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { checkThemeMotion } from "./check-theme-motion.mjs";

const [cmd, ...args] = process.argv.slice(2);
if (!cmd) throw new Error("usage: node dev/check-fill.mjs <command that prints a chat URL> [args…]");
const require = createRequire(process.env.PLAYWRIGHT_CORE ? `${process.env.PLAYWRIGHT_CORE}/` : import.meta.url);
const pw = require("playwright-core");
let failed = 0;
for (const engine of ["webkit", "chromium"]) {
  let url = execFileSync(cmd, args).toString().trim();
  if (process.env.ORIGIN) url = process.env.ORIGIN + url.slice(new URL(url).origin.length);
  const browser = await pw[engine].launch();
  const page = await browser.newPage();
  await page.goto(url);
  await page.waitForSelector("#root *");
  // A fresh profile (dev/check-layout.sh) opens the introduction over the chat: skip it, as a person may.
  await page.getByRole("button", { name: "Skip" }).click({ timeout: 2000 }).catch(() => {});
  await checkThemeMotion(page, engine);
  for (const [width, height] of [[1024, 768], [800, 600]]) {
    await page.setViewportSize({ width, height });
    for (const scale of ["1", "1.1", "1.25"]) {
      const r = await page.evaluate((scale) => {
        document.documentElement.style.setProperty("--ui-scale", scale);
        return { root: document.getElementById("root").getBoundingClientRect().bottom, window: innerHeight, page: document.documentElement.scrollHeight };
      }, scale);
      const ok = Math.abs(r.root - r.window) < 1 && r.page <= r.window;
      if (!ok) failed++;
      console.log(`${ok ? "ok  " : "FAIL"} ${engine} ${width}×${height} scale ${scale}: #root ends at ${Math.round(r.root)} of ${r.window}, page ${r.page} tall`);
      const trigger = page.locator('button[aria-label^="Model:"]').first();
      if (!(await trigger.waitFor({ timeout: 5000 }).then(() => true, () => false))) {
        failed++;
        const shown = await page.evaluate(() => [...document.querySelectorAll("button[aria-label]")].map((b) => b.getAttribute("aria-label")).join(" | ") || document.body.innerText.replace(/\s+/g, " "));
        console.log(`FAIL ${engine} ${width}×${height} scale ${scale}: no model menu button to open (buttons: ${shown.slice(0, 400)})`);
        continue;
      }
      const t = await trigger.boundingBox();
      await trigger.click();
      const menu = await page.waitForSelector('[role="menu"]', { timeout: 3000 }).catch(() => null);
      // Where the menu rests, not a frame of its opening animation (index.css: menus scale and slide in).
      if (menu) await menu.evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
      const m = menu ? await menu.boundingBox() : null;
      await page.keyboard.press("Escape");
      await page.waitForTimeout(200);
      const over = m && t && m.x < t.x + t.width - 1 && t.x < m.x + m.width - 1 && m.y < t.y + t.height - 1 && t.y < m.y + m.height - 1;
      const inside = m && m.x >= -1 && m.y >= -1 && m.x + m.width <= width + 1 && m.y + m.height <= height + 1;
      const fine = !!m && !over && inside;
      if (!fine) failed++;
      console.log(`${fine ? "ok  " : "FAIL"} ${engine} ${width}×${height} scale ${scale}: model menu ${m ? `${over ? "over its button" : "beside its button"}, ${inside ? "inside" : "outside"} the window` : "did not open"}${fine ? "" : ` (button ${JSON.stringify(t)}, menu ${JSON.stringify(m)})`}`);
    }
  }
  // A tall dialog keeps its buttons inside the window: rc.12's New routine (6vh + 88vh, multiplied by body's zoom)
  // ran past the bottom of a 960×600 window at 110 %, Save reachable only by its top pixels (walk, 2026-12-08 23:01).
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.getByRole("button", { name: "Routines" }).first().click({ timeout: 5000 }).catch(() => {});
  for (const [width, height] of [[960, 600], [800, 500]]) {
    await page.setViewportSize({ width, height });
    for (const scale of ["1", "1.1", "1.25"]) {
      await page.evaluate((scale) => document.documentElement.style.setProperty("--ui-scale", scale), scale);
      const opened = await page.getByRole("button", { name: "New routine" }).first().click({ timeout: 5000 }).then(() => true, () => false);
      const dialog = opened ? await page.waitForSelector('[role="dialog"]', { timeout: 3000 }).catch(() => null) : null;
      if (dialog) await dialog.evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
      const d = dialog ? await dialog.boundingBox() : null;
      const save = dialog ? await page.getByRole("button", { name: "Save", exact: true }).boundingBox() : null;
      if (dialog) {
        await page.keyboard.press("Escape");
        await page.waitForSelector('[role="dialog"]', { state: "detached", timeout: 3000 }).catch(() => {});
      }
      const fine = !!d && !!save && d.y >= -1 && d.y + d.height <= height + 1 && save.y + save.height <= height + 1;
      if (!fine) failed++;
      console.log(`${fine ? "ok  " : "FAIL"} ${engine} ${width}×${height} scale ${scale}: New routine ${d ? `ends at ${Math.round(d.y + d.height)}, Save at ${save ? Math.round(save.y + save.height) : "?"} of ${height}` : "did not open"}`);
    }
  }
  // A click on the arrow, not the label, must work at one fixed screen position.
  // Active scale used to move the edge out from under the pointer before mouseup.
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.evaluate(() => document.documentElement.style.setProperty("--ui-scale", "1"));
  await page.route("**/earendel/cloud", (route) => route.fulfill({ json: {
    enabled: true, daily_budget_usd: 2, providers: { anthropic: { enabled: false, has_key: false, models: [] } },
    today: { spent_usd: 0, calls: 0 }, chatgpt: { state: "disconnected" },
  } }));
  await page.getByRole("button", { name: /^Settings(?:\s*⌘,)?$/ }).first().click({ timeout: 5000 });
  const nav = page.getByRole("dialog", { name: "Settings" }).getByRole("navigation", { name: "Settings" });
  await nav.getByRole("button", { name: "Models", exact: true }).click({ timeout: 5000 });
  await nav.getByRole("button", { name: "Cloud providers", exact: true }).click({ timeout: 5000 });
  const disclosure = page.locator('[data-provider="anthropic"] button[aria-expanded]').first();
  await disclosure.waitFor({ timeout: 5000 });
  await disclosure.evaluate((b) => b.scrollIntoView({ block: "center", behavior: "instant" }));
  await page.waitForTimeout(250);
  const arrow = disclosure.locator("svg").last();
  const box = await arrow.boundingBox();
  const x = box.x + box.width / 2, y = box.y + box.height / 2;
  const states = [];
  for (const expected of [true, false, true, false]) {
    const before = await disclosure.getAttribute("aria-expanded");
    await page.mouse.click(x, y, { delay: 50 });
    await page.waitForTimeout(220);
    const pos = await arrow.boundingBox();
    const stable = pos && Math.abs(pos.x + pos.width / 2 - x) <= 2 && Math.abs(pos.y + pos.height / 2 - y) <= 3;
    const expanded = await disclosure.getAttribute("aria-expanded");
    const visible = await page.locator('[data-provider="anthropic"] input').first().isVisible();
    states.push(stable && before !== expanded && expanded === String(expected) && visible === expected);
  }
  const passed = states.every(Boolean);
  if (!passed) failed++;
  console.log(`${passed ? 'ok  ' : 'FAIL'} ${engine} cloud provider arrow: ${states.filter(Boolean).length}/4 clicks at a fixed point`);
  await browser.close();
}
process.exit(failed ? 1 : 0);
