// Every composer menu (model, reasoning, «+») and Settings › Appearance › Text's dropdowns (Interface scale, Chat
// text) open next to their button and wholly inside the window, and #root fills the window, at --ui-scale 1, 1.1 and
// 1.25 (Giuseppe, 2026-12-04, Shell Dev at 125%: menus far right and cut off, an empty band under the status bar).
// Run by main.swift in the Mac's own WKWebView. Prints one "ok"/"FAIL" line per check.
const out = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const r = (e) => { const b = e.getBoundingClientRect(); return { l: b.left, t: b.top, r: b.right, b: b.bottom }; };
const f = (x) => x.toFixed(0);
const down = (el) => { const b = el.getBoundingClientRect(); const o = { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerType: "mouse", pointerId: 1, isPrimary: true, clientX: b.left + b.width / 2, clientY: b.top + b.height / 2 }; el.dispatchEvent(new PointerEvent("pointerdown", o)); el.dispatchEvent(new MouseEvent("mousedown", o)); };
const up = (el) => { const b = el.getBoundingClientRect(); const o = { bubbles: true, cancelable: true, button: 0, pointerType: "mouse", pointerId: 1, isPrimary: true, clientX: b.left + b.width / 2, clientY: b.top + b.height / 2 }; el.dispatchEvent(new PointerEvent("pointerup", o)); el.dispatchEvent(new MouseEvent("mouseup", o)); el.dispatchEvent(new MouseEvent("click", o)); };
const opened = () => [...document.querySelectorAll("[role=menu], [role=listbox]")].filter((e) => e.getBoundingClientRect().width > 0 && e.getAttribute("data-state") !== "closed" && !e.closest('[data-state="closed"]'));
const esc = async () => { for (let i = 0; i < 3 && opened().length; i++) { for (const m of opened()) m.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); await sleep(350); } return opened().length === 0; };
const W = innerWidth, H = innerHeight;
const judge = (name, trig, pop) => {
  if (!pop) return `FAIL ${name}: nothing opened`;
  const a = r(trig), p = r(pop);
  const inside = p.l >= -0.5 && p.t >= -0.5 && p.r <= W + 0.5 && p.b <= H + 0.5;
  const covers = !(p.b <= a.t + 0.5 || p.t >= a.b - 0.5 || p.r <= a.l + 0.5 || p.l >= a.r - 0.5);
  const gap = p.b <= a.t ? a.t - p.b : p.t >= a.b ? p.t - a.b : 0;
  const hoff = Math.max(0, Math.max(a.l, p.l) - Math.min(a.r, p.r)); // horizontal distance when not overlapping in x
  const near = gap <= 12 && hoff <= 2;
  return `${inside && !covers && near ? "ok  " : "FAIL"} ${name}: button ${f(a.l)}-${f(a.r)} × ${f(a.t)}-${f(a.b)}, menu ${f(p.l)}-${f(p.r)} × ${f(p.t)}-${f(p.b)} (gap ${f(gap)}, inside ${inside}, covers ${covers})`;
};
const popper = () => opened().pop();
await sleep(1500);
// Off screen WebKit never ends an animation, so a closed menu would stay mounted: no animations in this probe.
{ const st = document.createElement("style"); st.textContent = "*, *::before, *::after { animation: none !important; }"; document.head.append(st); }
const btnByText = (re) => [...document.querySelectorAll("button")].find((b) => re.test(b.textContent.trim()) && b.offsetParent);
for (const scale of ["1", "1.1", "1.25"]) {
  document.documentElement.style.setProperty("--ui-scale", scale);
  await sleep(400);
  const root = document.getElementById("root").getBoundingClientRect().bottom;
  const bar = [...document.querySelectorAll("body *")].reduce((m, e) => Math.max(m, e.getBoundingClientRect().bottom), 0);
  out.push(`${Math.abs(root - H) < 1 && document.documentElement.scrollHeight <= H ? "ok  " : "FAIL"} scale ${scale} window ${W}×${H}: #root ends at ${root.toFixed(1)}, lowest element ${bar.toFixed(1)}, page ${document.documentElement.scrollHeight}`);
  const menus = [["model", () => [...document.querySelectorAll("button")].find((b) => / · /.test(b.textContent) && b.offsetParent && b.getBoundingClientRect().top > innerHeight / 2)], ["reasoning", () => [...document.querySelectorAll("button")].filter((b) => /^Auto$/.test(b.textContent.trim()) && b.offsetParent).pop()], ["+ (Add)", () => document.querySelector('button[aria-label="Add"]')]];
  for (const [name, find] of menus) {
    const t = find();
    if (!t) { out.push(`FAIL ${name}: no button`); continue; }
    if (opened().length) { out.push(`FAIL ${name}: a menu was already open`); continue; }
    down(t); await sleep(500);
    out.push(`scale ${scale} ` + judge(name, t, popper()));
    if (!(await esc())) out.push(`FAIL ${name}: stayed open after Escape`);
  }
}
// Settings › Appearance › Text
document.documentElement.style.removeProperty("--ui-scale");
const settings = btnByText(/^Settings/);
if (settings) { settings.click(); await sleep(1200); }
const nav = (re) => { const b = [...document.querySelectorAll("button, a, [role=tab], [role=link]")].find((x) => re.test(x.textContent.trim()) && x.offsetParent); b?.click(); return !!b; };
out.push("settings opened: " + !!settings + ", appearance: " + nav(/^Appearance/));
await sleep(800);
out.push("text: " + nav(/^Text$/));
await sleep(800);
for (const scale of ["1", "1.1", "1.25"]) {
  document.documentElement.style.setProperty("--ui-scale", scale);
  await sleep(400);
  const combos = [...document.querySelectorAll("[role=combobox]")].filter((c) => c.offsetParent);
  // The row of a dropdown: its closest ancestor holding no other dropdown; its text names it.
  const row = (c) => { let n = c; while (n.parentElement && n.parentElement.querySelectorAll("[role=combobox]").length === 1) n = n.parentElement; return n; };
  const labelled = (re) => combos.find((c) => re.test(row(c).textContent));
  for (const [name, re] of [["Interface scale", /Interface scale/], ["Chat text", /Chat text/]]) {
    const t = labelled(re);
    if (!t) { out.push(`FAIL scale ${scale} ${name}: no dropdown (${combos.length} on screen)`); continue; }
    t.scrollIntoView({ block: "center" }); await sleep(200);
    if (opened().length) { out.push(`FAIL ${name}: a menu was already open`); continue; }
    down(t); await sleep(600);
    out.push(`scale ${scale} ` + judge(name, t, popper()));
    if (!(await esc())) out.push(`FAIL ${name}: stayed open after Escape`);
  }
}
return out.join("\n");
