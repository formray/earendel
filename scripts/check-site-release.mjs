// Offline check. Pin the public release independently of the development VERSION.
// Optionally pass a saved GitHub release JSON to check the publication as well.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const version = "0.6.0-rc.21";
const label = "0.6.0 RC21";
const size = 895238928;
const sha = "281a303f41068eb2bf1ae93702c0be0864dab8b0798f4df05c434f19beda5d51";
const releases = "https://github.com/formray/earendel/releases";
const notes = releases + "/tag/v" + version;
const archive = "Earendel-" + version + ".zip";
const zip = releases + "/download/v" + version + "/" + archive;
if (process.argv[2]) {
  const data = JSON.parse(readFileSync(process.argv[2], "utf8"));
  assert.equal(data.tag_name, "v" + version);
  assert.equal(data.html_url, notes);
  assert.equal(data.draft, false);
  assert.equal(data.prerelease, true);
  const asset = data.assets.find(a => a.name === archive);
  assert.equal(asset?.browser_download_url, zip);
  assert.equal(asset.size, size);
  assert.equal(asset.digest, "sha256:" + sha);
  assert(data.assets.some(a => a.name === archive + ".sha256" && a.browser_download_url === zip + ".sha256"));
}

const source = path => readFileSync(new URL("../site/" + path, import.meta.url), "utf8");
const html = source("index.html");
// Local WebKit taints a canvas when it draws a neighbouring file:// SVG.
// The field samples the inline mark. Keep it identical to the tab icon.
const mark = html.match(/<svg id="earendel-mark"[^>]*>(.*?)<\/svg>/s)?.[1];
assert.ok(mark && source("assets/earendel-symbol-night.svg").includes(mark), "local field uses the Earendel artwork");
const window = {};
runInNewContext(source("js/i18n.js"), { window });
const { en, dyn } = window.EARENDEL_I18N;
const it = Object.fromEntries([...html.matchAll(/data-i18n="([^"]+)">([^<]*)</g)].map(([, k, v]) => [k, v]));
const links = [...html.matchAll(/<a\b([^>]*)href="([^"]+)"([^>]*)>/g)]
  .map(([, a, url, b]) => ({ url, key: (a + b).match(/data-i18n="([^"]+)"/)?.[1] }))
  .filter(link => link.url.startsWith(releases + "/"));
for (const key of ["hero.cta1", "req.dlBtn", "req.notes"]) {
  assert.deepEqual(links.filter(l => l.key === key).map(l => l.url), [key === "req.notes" ? notes : zip], key);
}
assert.deepEqual(links.filter(l => l.url.includes("/download/")).map(l => l.url).sort(), [zip, zip, zip + ".sha256"]);
assert(html.includes("<code>" + sha + "</code>"), "The displayed digest must identify the ZIP");
const older = links.filter(l => l.url.startsWith(releases + "/tag/") && l.url !== notes);
assert.deepEqual(older.map(l => l.url.split("/v").at(-1)), ["0.5.0-rc.1", ...[7, 6, 5, 4, 3].map(n => "0.4.0-rc." + n)]);
for (const [lang, text] of Object.entries({ it, en })) {
  for (const key of ["hero.cta1", "hero.f1", "get.title", "get.mac", "req.memv"]) {
    assert(text[key]?.includes(label), lang + " " + key);
  }
  assert(text["req.dlT"].includes(version));
  assert(text["req.dlT"].includes(size.toLocaleString(lang === "it" ? "it-IT" : "en-US")));
  assert(text[older[0].key]?.includes("0.5.0 RC1"));
  for (const link of older) {
    const rc = link.url.split("-rc.").at(-1);
    assert(text[link.key]?.includes("RC" + rc), lang + " " + link.key);
  }
  assert.match(text["req.diskv"], /72 GB.*2 GB/);
  assert.match(text["req.memv"], /M2 Max.*64 GB|64 GB.*M2 Max/);
  assert.match(text["fit.source"], /Metal/);
  assert.match(text["get.built"], /Tauri/);
  for (const [key, value] of Object.entries(text)) {
    if (key !== older[0].key) assert.doesNotMatch(value, /0\.5\.0|0\.7\.0|Open WebUI|Swift|32[.,]5\s*%/, lang + " " + key);
  }
  const plans = {
    16: ["Gemma 4 E4B", "32K"],
    32: ["Gemma 4 12B", "256K"],
    48: ["Inkling 2 Mini", "128K"],
    64: ["Qwen4 35B-A3B", "256K"],
    96: ["Qwen4 35B-A3B", "Gemma 4 E4B"]
  };
  for (const [ram, expected] of Object.entries(plans)) {
    const description = dyn[lang].fit[ram];
    for (const part of expected) assert(description.includes(part), lang + " " + ram + " GB " + part);
    assert.match(description, ram === "64" ? /M2 Max/ : /stim|estimat/i);
  }
}
console.log("Public Earendel", label, "ZIP, digest, notes, archive and memory copy verified in IT and EN.");
