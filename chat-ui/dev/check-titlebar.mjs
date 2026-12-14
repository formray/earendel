// The window's title bar stays the shell's at every interface scale: 52 window px tall, the first 92 px free for the
// traffic lights, the sidebar's buttons inside the sidebar and nothing over the chat's title, with a short and a long
// title and with the sidebar hidden (Giuseppe, 2026-12-04: at 125% the sidebar's last button sat on the title's first
// letter). In WebKit and Chromium at --ui-scale 1, 1.1, 1.25 and 1.5, sidebar 200, 214 and 260 px wide.
// A layout check needs a real browser, which the unit tests (jsdom) do not have.
//   node dev/check-titlebar.mjs <command that prints a chat URL, e.g. earendel-host chat open>
// The command runs once per engine (a ticket opens one page). Needs playwright-core and its browsers:
// PLAYWRIGHT_CORE=<folder holding node_modules/playwright-core> when it is not installed here.
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
const [cmd, ...args] = process.argv.slice(2);
if (!cmd) throw new Error("usage: node dev/check-titlebar.mjs <command that prints a chat URL> [args…]");
const require = createRequire(process.env.PLAYWRIGHT_CORE ? `${process.env.PLAYWRIGHT_CORE}/` : import.meta.url);
const pw = require("playwright-core");
const LONG = "A very long title for a chat that keeps going well past the width the top bar has for it, and then some more";
let failed = 0;
const report = (ok, what) => {
  if (!ok) failed++;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
};
for (const engine of ["webkit", "chromium"]) {
  const url = execFileSync(cmd, args).toString().trim();
  const browser = await pw[engine].launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(url);
  await page.waitForSelector('nav[aria-label="Chats"]');
  // The person's look and the sidebar's width arrive after the first paint: measure once they are applied.
  // (the page keeps its event stream open, so there is no network idle to wait for).
  await page.waitForTimeout(2500);
  // The chat's title is what the bar must leave alone: open a chat (a profile may start on a new one). With more than
  // one tab open the tab strip stands where the title was, so there is no title to measure: said, not thrown.
  await page.evaluate(() => {
    const row = document.querySelector('a[href^="#/c/"]');
    if (row) location.hash = row.getAttribute("href");
  });
  const titled = await page.waitForSelector("header[data-tauri-drag-region] h1", { timeout: 5000 }).then(() => true, () => false);
  if (!titled) {
    report(false, `${engine}: no chat title in the top bar (no chat in the list, or more than one tab open): use a profile with one chat in one tab`);
    await browser.close();
    continue;
  }
  // As the shell marks the page (frame/shell.ts), at the native zoom of 100%.
  await page.evaluate(() => (document.documentElement.dataset.shell = "tauri"));
  // What the person sees: measured after the change has been drawn (WebKit lays out a step late when asked at once).
  const frames = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  for (const scale of ["1", "1.1", "1.25", "1.5"]) {
    for (const width of [200, 214, 260]) {
      await page.evaluate(
        ({ scale, width, long }) => {
          document.documentElement.style.setProperty("--ui-scale", scale);
          document.querySelector('nav[aria-label="Chats"]').style.width = `${width}px`;
          document.querySelector("header[data-tauri-drag-region] h1").textContent = long;
        },
        { scale, width, long: LONG },
      );
      await frames();
      const r = await page.evaluate(
        () => {
          const nav = document.querySelector('nav[aria-label="Chats"]');
          const head = nav.querySelector("[data-tauri-drag-region]");
          const bar = document.querySelector("main header[data-tauri-drag-region], header[data-tauri-drag-region]");
          const title = bar.querySelector("h1");
          const box = (e) => e.getBoundingClientRect();
          const buttons = [...head.querySelectorAll("button")].map(box);
          const right = bar.querySelector(":scope > .ml-auto");
          return {
            navRight: box(nav).right,
            headHeight: box(head).height,
            barHeight: box(bar).height,
            label: box(head.querySelector("span")).left,
            buttonsRight: Math.max(...buttons.map((b) => b.right)),
            buttonsLeft: Math.min(...buttons.map((b) => b.left)),
            titleLeft: box(title).left,
            titleRight: box(title).right,
            rightGroup: right ? box(right).left : Infinity,
          };
        },
      );
      const at = `${engine} scale ${scale} sidebar ${width}`;
      report(Math.abs(r.headHeight - 52) < 1 && Math.abs(r.barHeight - 52) < 1, `${at}: bars ${r.headHeight.toFixed(1)} and ${r.barHeight.toFixed(1)} px tall (52)`);
      report(r.label >= 92 - 0.5 && r.buttonsLeft >= 92 - 0.5, `${at}: sidebar's title bar starts at ${r.label.toFixed(1)}, buttons at ${r.buttonsLeft.toFixed(1)} (traffic lights end at 92)`);
      report(r.buttonsRight <= r.navRight + 0.5, `${at}: sidebar's buttons end at ${r.buttonsRight.toFixed(1)}, sidebar at ${r.navRight.toFixed(1)}`);
      report(r.titleLeft >= r.navRight && r.titleRight <= r.rightGroup + 0.5, `${at}: long title from ${r.titleLeft.toFixed(1)} to ${r.titleRight.toFixed(1)}, right buttons from ${r.rightGroup.toFixed(1)}`);
    }
    // The sidebar hidden: the top bar leaves the traffic lights their 92 px.
    await page.getByRole("button", { name: "Hide the sidebar" }).click();
    await frames();
    await page.waitForTimeout(300); // the sidebar slides (220 ms) when motion is not reduced
    const first = await page.evaluate(() => {
      const bar = document.querySelector("header[data-tauri-drag-region]");
      return { left: bar.firstElementChild.getBoundingClientRect().left, height: bar.getBoundingClientRect().height };
    });
    report(first.left >= 92 - 0.5 && Math.abs(first.height - 52) < 1, `${engine} scale ${scale} sidebar hidden: first control at ${first.left.toFixed(1)}, bar ${first.height.toFixed(1)} px tall`);
    await page.getByRole("button", { name: "Show the sidebar" }).click();
    await frames();
    await page.waitForTimeout(300); // the sidebar slides (220 ms) when motion is not reduced
  }
  await browser.close();
}
process.exit(failed ? 1 : 0);
