// Quick Entry's panel (shell/app/src/quick_entry.rs): it draws the state the shell sends and hands
// back what the person types, Return (send) and Esc (close). The texts are the Swift panel's.
// The microphone (Settings › Voice › Dictation; the Swift app's QuickEntryDictation): the first press
// of it or of its key records, the second has the shell transcribe the recording on this Mac and adds
// the text to the field; nothing is sent. The longest recording (Settings › Voice) stops by itself.
(function () {
  "use strict";
  var invoke = window.__TAURI_INTERNALS__.invoke;
  var TEXT = {
    it: { placeholder: "Scrivi ad Arc…", field: "Messaggio per Arc", session: "Sessione", hint: "Invio per inviare · Esc per chiudere", send: "Invia", sending: "Invio…", waiting: "Attendo la chat per inviare il testo ({s} s)." },
    en: { placeholder: "Write to Arc…", field: "Message for Arc", session: "Session", hint: "Return to send · Esc to close", send: "Send", sending: "Sending…", waiting: "Waiting for the chat to send your text ({s} s)." }
  };
  var field = document.getElementById("field");
  var target = document.getElementById("target");
  var send = document.getElementById("send");
  var status = document.getElementById("status");
  var mic = document.getElementById("mic");
  var view = null;
  var ticker = null;
  // idle → starting (asking for the microphone) → listening → transcribing → idle.
  var dictating = "idle";
  var recorder = null;
  var stream = null;
  var chunks = [];
  var limit = null;
  var discard = false;
  // Why the last dictation failed, until the next one or a send.
  var micSay = "";

  function say(text) {
    status.textContent = text || "";
    status.hidden = !text;
  }

  function render(v) {
    var was = view;
    view = v;
    var t = v.english ? TEXT.en : TEXT.it;
    document.documentElement.lang = v.english ? "en" : "it";
    field.placeholder = t.placeholder;
    field.setAttribute("aria-label", t.field);
    document.getElementById("label").textContent = t.session;
    target.setAttribute("aria-label", t.session);
    document.getElementById("hint").textContent = t.hint;
    send.textContent = t.send;
    if (field.value !== v.text) field.value = v.text;
    target.textContent = "";
    v.options.forEach(function (o, i) {
      var option = document.createElement("option");
      option.value = String(i);
      option.textContent = o.title;
      target.appendChild(option);
    });
    target.selectedIndex = v.selected;
    field.disabled = send.disabled = v.sending;
    clearInterval(ticker);
    ticker = null;
    if (v.sending) {
      var started = Date.now();
      say(t.sending);
      ticker = setInterval(function () {
        say(t.waiting.replace("{s}", String(Math.round((Date.now() - started) / 1000))));
      }, 1000);
    } else {
      say(v.status || micSay);
    }
    showMic();
    if (!v.open) cancelDictation();
    if (v.open && !v.sending && (!was || !was.open || was.sending)) field.focus();
  }

  function showMic() {
    var d = view && view.dictation;
    mic.hidden = !d;
    if (!d) return;
    var words = dictating === "listening" ? d.listening : dictating === "transcribing" ? d.transcribing : d.idle;
    mic.title = words;
    mic.setAttribute("aria-label", words);
    mic.dataset.state = dictating === "starting" ? "idle" : dictating;
    mic.disabled = dictating === "transcribing" || view.sending;
  }

  function release() {
    if (stream) stream.getTracks().forEach(function (t) { t.stop(); });
    stream = null;
    clearTimeout(limit);
    limit = null;
  }

  function settle(state, why) {
    dictating = state;
    if (why !== undefined) {
      micSay = why;
      say(why || (view && view.status));
    }
    showMic();
  }

  // The text at the end of the field, one space after what is there (the Swift panel's way).
  function insert(text) {
    if (!text) return;
    var current = field.value;
    field.value = !current ? text : current + (/\s$/.test(current) ? "" : " ") + text;
    invoke("quick_entry_typed", { text: field.value });
    if (view && view.open) {
      field.focus();
      field.setSelectionRange(field.value.length, field.value.length);
    }
  }

  function dictate() {
    var d = view && view.dictation;
    if (!d || !view.open || view.sending) return;
    if (dictating === "listening") return stopRecording();
    if (dictating !== "idle") return;
    settle("starting", "");
    if (!navigator.mediaDevices || !window.MediaRecorder) return settle("idle", d.failed);
    navigator.mediaDevices.getUserMedia({ audio: true }).then(function (s) {
      if (dictating !== "starting") {
        // The panel closed while macOS asked.
        s.getTracks().forEach(function (t) { t.stop(); });
        return;
      }
      stream = s;
      chunks = [];
      discard = false;
      try {
        recorder = new MediaRecorder(s);
      } catch (e) {
        release();
        return settle("idle", d.failed);
      }
      recorder.ondataavailable = function (e) {
        if (e.data && e.data.size) chunks.push(e.data);
      };
      recorder.onstop = finish;
      recorder.start(250);
      settle("listening");
      if (d.maxSeconds > 0) {
        limit = setTimeout(function () {
          if (dictating === "listening") stopRecording();
        }, d.maxSeconds * 1000);
      }
    }, function (e) {
      var refused = e && (e.name === "NotAllowedError" || e.name === "SecurityError");
      settle("idle", refused ? d.microphone : d.failed);
    });
  }

  function stopRecording() {
    clearTimeout(limit);
    limit = null;
    settle("transcribing");
    if (recorder && recorder.state !== "inactive") recorder.stop();
  }

  function finish() {
    var type = (recorder && recorder.mimeType) || "audio/webm";
    var failed = view && view.dictation ? view.dictation.failed : "";
    recorder = null;
    release();
    var blob = new Blob(chunks, { type: type });
    chunks = [];
    if (discard || !blob.size) {
      discard = false;
      return settle("idle");
    }
    blob.arrayBuffer().then(function (buffer) {
      return invoke("quick_entry_transcribe", new Uint8Array(buffer), { headers: { "X-Media-Type": type } });
    }).then(function (text) {
      settle("idle");
      insert(text);
    }, function (why) {
      settle("idle", typeof why === "string" ? why : failed);
    });
  }

  // The panel went (Esc, the key, a send): a recording is dropped, the microphone released.
  function cancelDictation() {
    if (dictating === "starting") {
      settle("idle");
    } else if (dictating === "listening") {
      discard = true;
      stopRecording();
    }
  }

  function submit() {
    if (!view || view.sending) return;
    micSay = "";
    invoke("quick_entry_send", { text: field.value, selected: target.selectedIndex });
  }

  field.addEventListener("input", function () {
    invoke("quick_entry_typed", { text: field.value });
  });
  send.addEventListener("click", submit);
  mic.addEventListener("click", dictate);
  window.addEventListener("keydown", function (e) {
    var key = view && view.dictation && view.dictation.key;
    if (key && e.code === key.code && e.metaKey === key.meta && e.ctrlKey === key.ctrl && e.altKey === key.alt && e.shiftKey === key.shift) {
      e.preventDefault();
      if (!e.repeat) dictate();
    } else if (e.key === "Escape") {
      e.preventDefault();
      invoke("quick_entry_close");
    } else if (e.key === "Enter" && !e.isComposing && document.activeElement === field) {
      e.preventDefault();
      submit();
    }
  });
  window.addEventListener("quick-entry:view", function (e) {
    render(e.detail);
  });
  invoke("quick_entry_view").then(render);
})();
