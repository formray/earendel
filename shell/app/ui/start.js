// The start-up screen: draws the shell's state (shell/app/src/shell.rs `Startup`), one line per
// reason the host gives (GET /system), with Retry, Open anyway and Quit.
(function () {
  const T = window.__TAURI__;
  const $ = (id) => document.getElementById(id);
  const REASONS = {
    host_down: ["Earendel's local service is not running.", "Setup starts it; Retry runs setup again.", "bad"],
    host_not_answering: ["Earendel's local service is starting.", "It prepares its sessions before it answers.", "warn"],
    no_token: ["Waiting for the chat's key.", "The local service creates it at its first start.", "warn"],
    unauthorized: ["The chat's key changed.", "Reading it again.", "warn"],
    chat_unavailable: ["This local service has no chat protocol.", "Another Earendel (an older version) may be running: quit it, then Retry.", "bad"],
    engine_unreachable: ["The model engine is not answering yet.", "It starts with setup; a model may still be loading.", "warn"],
    no_chat_model: ["No chat model is installed yet.", "Setup downloads it; you can open the chat and choose another model.", "warn"],
    setup_running: ["Setup is still running.", "", "warn"],
  };
  const PHASES = { setup: "Setup", setup_failed: "Setup stopped", waiting: "Checking the local service", gave_up: "Not ready", open: "Opening the chat", quitting: "Quitting" };
  function reasonRows(r) {
    if (!r) return [];
    if (r.state === "waiting") return r.reasons.map((x) => x.kind === "other" ? ["Not ready: " + x.name, "", "warn"] : REASONS[x.kind] || [x.kind, "", "warn"]);
    if (r.state === "ready") return [];
    const row = REASONS[r.state] || [r.state, "", "warn"];
    if (r.state === "chat_unavailable") return [[row[0], row[1] + " (HTTP " + r.status + ")", row[2]]];
    if (r.state === "host_not_answering" && r.detail) return [[row[0], row[1], row[2]]];
    return [row];
  }
  let started = Date.now();
  function draw(s) {
    started = Date.now() - (s.elapsed_ms || 0);
    $("phase").textContent = PHASES[s.phase] || s.phase;
    const step = s.step && s.step.kind === "step" ? s.step : null;
    if (s.phase === "setup") {
      $("heading").textContent = step && step.message ? step.message : "Preparing Earendel";
      $("detail").textContent = s.detail || "";
    } else if (s.phase === "setup_failed") {
      $("heading").textContent = "Setup stopped.";
      $("detail").textContent = "What is already downloaded stays.";
    } else if (s.phase === "waiting") {
      $("heading").textContent = "Almost ready";
      $("detail").textContent = "Asking the local service what is missing.";
    } else if (s.phase === "gave_up") {
      $("heading").textContent = "Earendel is not ready.";
      $("detail").textContent = "";
    } else if (s.phase === "open") {
      $("heading").textContent = "Opening the chat";
      $("detail").textContent = "";
    } else if (s.phase === "quitting") {
      $("heading").textContent = "Quitting Earendel";
      $("detail").textContent = "Stopping the work in progress and the local service.";
    }
    const pct = step && typeof step.percent === "number" ? step.percent : null;
    $("bar").hidden = pct === null || s.phase !== "setup";
    if (pct !== null) $("fill").style.width = pct.toFixed(1) + "%";
    const rows = s.phase === "setup" ? [] : reasonRows(s.readiness);
    $("reasons").replaceChildren(...rows.map(([title, hint, tone]) => {
      const li = document.createElement("li");
      li.className = tone;
      const b = document.createElement("b");
      b.textContent = title;
      const sp = document.createElement("span");
      sp.textContent = hint;
      li.append(b, sp);
      return li;
    }));
    $("error").hidden = !s.error;
    $("error").textContent = s.error || "";
    const stuck = s.phase === "setup_failed" || s.phase === "gave_up";
    $("retry").hidden = !(stuck || s.phase === "waiting");
    $("anyway").hidden = !(s.phase === "waiting" && s.readiness && s.readiness.state === "waiting");
    $("log").textContent = (s.log || []).join("\n");
  }
  setInterval(() => { $("clock").textContent = Math.round((Date.now() - started) / 1000) + " s"; }, 500);
  $("retry").onclick = () => T.core.invoke("retry_setup");
  $("anyway").onclick = () => T.core.invoke("open_chat_anyway");
  $("quit").onclick = () => T.core.invoke("quit_app");
  T.event.listen("shell-state", (e) => draw(e.payload));
  T.core.invoke("startup_state").then(draw);
})();
