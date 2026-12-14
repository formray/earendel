// Placeholder for the web chat (session 6 builds the real one): proves the shell's contract —
// the session token from the shell, the host's API with a Bearer header from tauri://localhost
// (chat-protocol.md §2), and every bridge call (shell/bridge.d.ts).
(async function () {
  const $ = (id) => document.getElementById(id);
  const shell = window.earendelShell;
  const out = (line) => { $("out").textContent = line + "\n" + $("out").textContent; };
  const info = await shell.info();
  const token = await shell.token();
  const api = (path) => fetch(info.host + "/earendel/chat/v1" + path, { headers: { Authorization: "Bearer " + token } }).then((r) => r.json());
  const sys = await api("/system");
  const rows = { "Host": info.host, "Protocol": sys.protocol, "Host version": sys.host_version, "Ready": JSON.stringify(sys.ready), "Reasons": (sys.reasons || []).join(", ") || "none", "Shell": info.version + " (" + info.platform + ")" };
  $("system").replaceChildren(...Object.entries(rows).flatMap(([k, v]) => { const dt = document.createElement("dt"); dt.textContent = k; const dd = document.createElement("dd"); dd.textContent = v; return [dt, dd]; }));
  const list = await api("/conversations?limit=20");
  $("conversations").replaceChildren(...(list.conversations || []).map((c) => { const li = document.createElement("li"); li.textContent = c.title || c.id; const s = document.createElement("small"); s.textContent = "  " + new Date(c.updated_at).toLocaleString(); li.append(s); return li; }));
  if (!(list.conversations || []).length) $("conversations").textContent = "No conversations yet.";
  let last = null;
  $("pick").onclick = async () => { const paths = await shell.pickFiles({ multiple: true }); out("picked: " + JSON.stringify(paths)); if (paths.length) { last = paths[0]; $("reveal").disabled = false; } };
  $("reveal").onclick = () => shell.revealInFinder(last).then(() => out("revealed " + last), (e) => out("reveal failed: " + e));
  $("link").onclick = () => { const a = document.createElement("a"); a.href = "https://tauri.app"; a.click(); out("link clicked: https://tauri.app"); };
  $("notify").onclick = () => shell.notify({ title: "Earendel", body: "A job finished (test notification)." }).then(() => out("notification sent"), (e) => out("notify failed: " + e));
  const drop = $("drop");
  drop.ondragover = (e) => { e.preventDefault(); drop.classList.add("over"); };
  drop.ondragleave = () => drop.classList.remove("over");
  drop.ondrop = (e) => { e.preventDefault(); drop.classList.remove("over"); const files = [...e.dataTransfer.files].map((f) => f.name + " (" + f.size + " bytes, " + (f.type || "unknown type") + ")"); out("dropped: " + files.join(", ")); };
  window.addEventListener("earendel:menu", (e) => out("menu: " + e.detail.id));
  window.addEventListener("earendel:files", (e) => out("menu attach: " + JSON.stringify(e.detail.paths)));
})().catch((e) => { document.getElementById("out").textContent = "error: " + e; });
