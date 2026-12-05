// Earendel's own words on the chat page in the chat's language (docs/i18n.md). Each section writes
// its text in Italian through t(…); when the chat is English (localStorage "locale", which the
// app sets from Impostazioni › Generale) the English comes from window.__earendelEN, the app's
// Resources/en.lproj/Loader.strings. {{name}} stands for a value: t("Scarica {{name}}", {name: n}).
// A section that runs alone (a test) falls back to the Italian.
(function () {
  function english() {
    try { return /^en/i.test(localStorage.getItem("locale") || ""); } catch (e) { return false; }
  }
  window.__earendelText = function (text, values) {
    var table = window.__earendelEN || {};
    var out = english() && typeof table[text] === "string" ? table[text] : text;
    return out.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; });
  };
  window.__earendelEnglish = english;
})();

// One watcher of the page for the sections that react to Open WebUI's DOM changes (audit
// 2026-11-29: each had its own MutationObserver, and the usage tooltip, the "+" menu and the avatars
// scanned the whole document on every change while an answer streamed). Changes are gathered and
// handed over once per animation frame, before the page is painted, with the nodes added since the
// last frame; a hidden page (no frames) gets them within 100 ms. A section run alone (a test) has
// no window.__earendelDom and keeps its own observer.
(function () {
  if (typeof window === "undefined" || typeof document === "undefined" || typeof MutationObserver !== "function" ||
      !document.documentElement || window.__earendelDom) return;
  var subscribers = [];
  var added = [];
  var queued = false;
  var frame = 0;
  var timer = 0;
  function flush() {
    if (!queued) return;
    queued = false;
    if (frame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
    if (timer) clearTimeout(timer);
    frame = timer = 0;
    var batch = added;
    added = [];
    for (var i = 0; i < subscribers.length; i++) {
      try { subscribers[i](batch); } catch (error) { if (typeof console !== "undefined" && console.error) console.error("earendel: page watcher", error); }
    }
  }
  function schedule() {
    if (queued) return;
    queued = true;
    if (typeof requestAnimationFrame === "function") frame = requestAnimationFrame(flush);
    timer = setTimeout(flush, 100);
  }
  new MutationObserver(function (records) {
    for (var i = 0; i < records.length; i++) {
      var nodes = records[i].addedNodes;
      for (var j = 0; nodes && j < nodes.length; j++) added.push(nodes[j]);
    }
    schedule();
  }).observe(document.documentElement, {childList: true, subtree: true});
  // The elements matching `selector` in or around the added nodes: each node's own nearest match
  // (a text node set inside a matching element) and the matches inside it.
  function within(nodes, selector) {
    var found = [];
    for (var i = 0; i < nodes.length; i++) {
      var node = nodes[i];
      var element = node && node.nodeType === 1 ? node : node && node.parentElement;
      if (!element || (element.isConnected === false)) continue;
      var hit = typeof element.closest === "function" ? element.closest(selector) : null;
      if (hit && found.indexOf(hit) < 0) found.push(hit);
      if (node.nodeType === 1 && typeof element.querySelectorAll === "function") {
        var inner = element.querySelectorAll(selector);
        for (var k = 0; k < inner.length; k++) if (found.indexOf(inner[k]) < 0) found.push(inner[k]);
      }
    }
    return found;
  }
  window.__earendelDom = {
    on: function (callback) { subscribers.push(callback); },
    within: within,
    flush: flush,
  };
})();

// Puts Scarica next to a file in the chat. Open WebUI loads this file.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var cache = { id: "", files: [], at: 0, shape: "" };
  var previewRequest = 0;
  var previewController = null;
  // Open WebUI's file dialog shows a file from its bytes only for these (PDF, images, audio, sheets,
  // Word, PowerPoint); for any other file it shows the extracted data.content, which a file the chat
  // made does not have («No content»). A file an answer carries that is not one of these opens in this
  // loader's pane with its real bytes, as a .txt always does.
  var DIALOG_PREVIEWS = /\.(pdf|png|jpe?g|gif|webp|svg|bmp|ico|mp3|wav|ogg|m4a|webm|xlsx?|csv|docx|pptx)$/i;
  function readsItself(file) {
    return /\.txt$/i.test(file.name) || (file.role === "assistant" && !DIALOG_PREVIEWS.test(file.name));
  }

  function chatId() {
    var match = location.pathname.match(/\/c\/([^/]+)/);
    return match ? match[1] : "";
  }

  function filesOf(chat) {
    var messages = (((chat || {}).chat || {}).history || {}).messages || {};
    var found = [];
    Object.keys(messages).forEach(function (key) {
      var files = messages[key] && messages[key].files;
      if (!files) return;
      files.forEach(function (file) {
        if (file && ["file", "audio", "video"].includes(file.type) && file.id && file.name) {
          found.push(Object.assign({}, file, { messageId: key, role: messages[key].role }));
        }
      });
    });
    return found;
  }

  // The chat's files, read again only when the page shows something new (audit 2026-11-29: the
  // whole chat was fetched every 5 s): another chat, another message, a turn that ends (its
  // streaming cursor goes, or ResponseMessage.svelte draws the buttons of a done message: a job that
  // showed only status lines never has the cursor), or a minute since the last read. A failed read
  // keeps the list it had.
  var REREAD_MS = 60000;
  function shape() {
    var boxes = document.querySelectorAll('[id^="message-"]');
    var done = document.querySelectorAll(".buttons button");
    var busy = typeof document.querySelector === "function" && document.querySelector("#response-content-container .animate-pulse");
    return chatId() + "|" + boxes.length + "|" + done.length + "|" + (busy ? "busy" : "idle");
  }
  function loadFiles() {
    var id = chatId();
    if (!id) return Promise.resolve([]);
    var now = shape();
    var known = cache.id === id;
    if (known && cache.shape === now && Date.now() - cache.at < REREAD_MS) return Promise.resolve(cache.files);
    return fetch("/api/v1/chats/" + id, { credentials: "include" })
      .then(function (response) {
        if (!response.ok) throw new Error("chat " + response.status);
        return response.json();
      })
      .then(function (chat) {
        var files = filesOf(chat);
        cache = { id: id, files: files, at: Date.now(), shape: now };
        return files;
      })
      .catch(function () {
        return known ? cache.files : [];
      });
  }

  function scarica(file) {
    var link = document.createElement("a");
    link.className = "earendel-scarica";
    link.dataset.fileId = file.id;
    link.href = contentUrl(file.id) + "?attachment=true";
    link.setAttribute("download", file.name);
    link.textContent = t("Scarica");
    link.title = t("Scarica {{name}}", {name: file.name});
    link.style.cssText = [
      "display:inline-flex",
      // In a flex column (the attachment above a person's message) a link is stretched to the
      // whole width: rc1 trial row 31 showed a full-width "Scarica" bar. It keeps its own size.
      "align-self:flex-start",
      "width:max-content",
      "align-items:center",
      "margin:0 0 0 8px",
      "padding:4px 10px",
      "border:1px solid currentColor",
      "border-radius:999px",
      "font:600 14px/1 system-ui,sans-serif",
      "text-decoration:none",
      "white-space:nowrap",
      "cursor:pointer",
    ].join(";");
    link.addEventListener("click", function (event) {
      event.stopPropagation();
    });
    return link;
  }

  function playerKind(file) {
    if (file.type === "video" || file.type === "audio") return file.type;
    var mime = typeof file.content_type === "string" && file.content_type.split("/")[0];
    return mime === "video" || mime === "audio" ? mime : "";
  }

  function contentUrl(id) {
    return "/api/v1/files/" + encodeURIComponent(id) + "/content";
  }

  function mediaPlayer(kind, url, name) {
    var player = document.createElement(kind);
    player.controls = true;
    player.preload = "metadata";
    player.setAttribute("aria-label", name);
    player.style.width = "100%";
    if (kind === "video") {
      player.playsInline = true;
      player.style.height = "auto";
      // WebKit decodes the first frame for a paused video when the URL selects a media time.
      url += "#t=0.001";
    }
    player.src = url;
    return player;
  }

  var inlinePlayers = new Map();
  function placePlayers(files) {
    var visible = new Set();
    files.forEach(function (file) {
      var kind = playerKind(file);
      if (!kind || file.role !== "assistant") return;
      var key = file.messageId + "/" + file.id;
      if (visible.has(key)) return;
      var message = document.getElementById("message-" + file.messageId);
      var content = message && message.querySelector("#response-content-container");
      if (!content) return;
      var url = contentUrl(file.id);
      // A new delivery has a typed source and a chip. Older answers only have the chip and MIME.
      if (file.type !== "file" && file.url !== url) return;
      var player = inlinePlayers.get(key);
      if (!player || player.parentElement !== content.parentElement) {
        if (player) player.remove();
        player = mediaPlayer(kind, url, file.name);
        content.before(player);
        inlinePlayers.set(key, player);
      }
      visible.add(key);
    });
    inlinePlayers.forEach(function (player, key) {
      if (!visible.has(key)) {
        player.remove();
        inlinePlayers.delete(key);
      }
    });
  }

  // The pinned FileItem component binds the rendered file to its own button. A redelivery
  // can be visible before /chats contains it; its message and payload are already known here.
  function renderedFile(node) {
    var item = node && node.__earendelFile;
    if (!item || item.type !== "file" || !item.id || !item.name) return null;
    var message = node.closest('[id^="message-"]');
    if (!message) return null;
    return Object.assign({}, item, { messageId: message.id.slice(8),
      role: message.querySelector("#response-content-container") ? "assistant" : "user" });
  }

  function place(node, file, latest) {
    // Equal names in different turns/branches are different artifacts. Bind
    // the control to the saved message, never to filename alone.
    var message = node.closest('[id^="message-"]');
    if (!message || message.id !== "message-" + file.messageId) return;
    var text = node.textContent || "";
    if (!node.__earendelFile && (!text.includes(file.name) || text.length > file.name.length + 48)) return;
    if (node.classList.contains("earendel-scarica")) return;
    var kind = file.role === "assistant" && playerKind(file);
    if (node.tagName === "BUTTON" && (kind || readsItself(file))) {
      // The pinned upstream opens a text card from indexed data.content, which
      // is absent for an owned writer attachment. Read its real bytes instead.
      node.dataset.earendelPreviewId = file.id;
      node.dataset.earendelPreviewName = file.name;
      node.dataset.earendelPreviewKind = kind || "";
    }
    var host = node.tagName === "BUTTON" && node.parentElement ? node.parentElement : node;
    var next = host.nextElementSibling;
    if (!(next && next.classList.contains("earendel-scarica") && next.dataset.fileId === file.id)) {
      if (next && next.classList.contains("earendel-scarica")) next.remove();
      next = scarica(file);
      host.insertAdjacentElement("afterend", next);
    }
    if (file.role === "assistant" && node.tagName === "BUTTON") {
      var newer = latest.get(file.id);
      if (!newer) latest.set(file.id, file.messageId);
      // Edits reuse the same stored ID. Only show its last chip on the branch on screen.
      if (newer && newer !== file.messageId) {
        node.dataset.earendelRevised = next.dataset.earendelRevised = "1";
        node.style.display = next.style.display = "none";
      } else if (node.dataset.earendelRevised || next.dataset.earendelRevised) {
        delete next.dataset.earendelRevised;
        delete node.dataset.earendelRevised;
        node.style.display = "";
        next.style.display = "inline-flex";
      }
    }
  }

  function attach(files) {
    placePlayers(files);
    var cards = files.filter(function (file) { return file.type === "file"; });
    var nodes = document.querySelectorAll("button, a[href='#']");
    var latest = new Map();
    Array.from(nodes).reverse().forEach(function (node) {
      var rendered = renderedFile(node);
      if (rendered) return place(node, rendered, latest);
      cards.forEach(function (file) {
        place(node, file, latest);
      });
    });
  }

  // A Svelte update can replace both responses in one render. Wait until their nodes
  // are mounted, then bind the visible branch in document order without fetching the chat.
  var renderPending = false;
  function filesRendered() {
    if (renderPending) return;
    renderPending = true;
    Promise.resolve().then(function () {
      renderPending = false;
      attach(cache.id === chatId() ? cache.files : []);
    });
  }
  if (typeof window !== "undefined") window.__earendelFileRendered = filesRendered;

  var timer = 0;
  function start() {
    if (!document.body) return;
    filesRendered();
    refresh();
    timer = setInterval(refresh, 5000);
    document.addEventListener("click", openInstead, true);
  }
  function refresh() {
    loadFiles().then(attach);
  }

  function fileTarget(node) {
    if (!node || !node.closest) return null;
    var card = node.closest("button[data-earendel-preview-id]");
    if (card) return {
      url: contentUrl(card.dataset.earendelPreviewId),
      kind: card.dataset.earendelPreviewKind,
      name: card.dataset.earendelPreviewName,
    };
    var link = node.closest("a");
    if (!link || link.classList.contains("earendel-scarica")) return null;
    var href = link.getAttribute("href") || "";
    if (href.indexOf("/api/v1/files/") === -1 || href.indexOf("/content") === -1) return null;
    if (href.indexOf("attachment=true") !== -1 || link.hasAttribute("download")) return null;
    return { url: link.href, name: (link.textContent || "File").trim() };
  }

  function openInstead(event) {
    var target = fileTarget(event.target);
    if (!target) return;
    event.preventDefault();
    event.stopPropagation();
    showFile(target.url, target.name, target.kind);
  }

  function textType(type) {
    return /^text\/|[/+](json|xml|javascript|ecmascript|x-sh|x-yaml|yaml|toml)\b/i.test(type || "");
  }
  function binaryType(type) {
    return /^(audio|video|font)\/|^application\/(pdf|zip|gzip|x-gzip|x-tar|x-7z-compressed|x-rar-compressed|x-bzip2|vnd\.)/i.test(type || "");
  }
  function binary(head) {
    if (head.indexOf("\u0000") !== -1) return true;
    var bad = head.split("\uFFFD").length - 1;
    return head.length > 0 && bad / head.length > 0.1;
  }

  function closeAttachment() {
    var pane = document.getElementById("earendel-file");
    if (!pane) return;
    previewRequest += 1;
    if (previewController) previewController.abort();
    pane.remove();
  }
  if (typeof window !== "undefined") window.__earendelCloseAttachment = closeAttachment;

  function showFile(url, name, kind) {
    var pane = document.getElementById("earendel-file");
    if (!pane) {
      pane = document.createElement("aside");
      pane.id = "earendel-file";
      // Open WebUI's .app holds both the conversation and the composer. Give the
      // attachment its own width; neither reading nor typing is hidden behind it.
      var split = document.createElement("style");
      split.textContent = ":root{--earendel-attachment-width:min(440px,42vw)}" +
        ".app:has(#main-content){max-width:calc(100% - var(--earendel-attachment-width));contain:layout;overflow:clip}";
      pane.appendChild(split);
      pane.style.cssText = [
        "position:fixed",
        "top:0",
        "right:0",
        "bottom:0",
        "width:var(--earendel-attachment-width)",
        "box-sizing:border-box",
        "z-index:10000",
        "display:flex",
        "flex-direction:column",
        "background:#1c1c1e",
        "color:#f5f5f7",
        "border-left:1px solid rgba(255,255,255,.14)",
      ].join(";");
      var bar = document.createElement("div");
      bar.style.cssText = "display:flex;align-items:center;gap:12px;padding:12px 14px;border-bottom:1px solid rgba(255,255,255,.08)";
      var title = document.createElement("div");
      title.id = "earendel-file-name";
      title.style.cssText = "flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font:600 15px/1.3 system-ui,sans-serif";
      var close = document.createElement("button");
      close.type = "button";
      close.textContent = t("Chiudi");
      close.style.cssText = "border:1px solid currentColor;background:transparent;color:inherit;border-radius:999px;padding:6px 12px;cursor:pointer;font:600 14px system-ui,sans-serif";
      close.addEventListener("click", closeAttachment);
      var body = document.createElement("div");
      body.id = "earendel-file-body";
      body.style.cssText = "flex:1;overflow:auto;padding:16px 18px;white-space:pre-wrap;font:16px/1.5 ui-monospace,monospace";
      bar.appendChild(title);
      bar.appendChild(close);
      pane.appendChild(bar);
      pane.appendChild(body);
      document.body.appendChild(pane);
      var bridge = typeof window !== "undefined" && window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.earendelAttachment;
      if (bridge) bridge.postMessage({open: true});
    }
    document.getElementById("earendel-file-name").textContent = name || "File";
    var body = document.getElementById("earendel-file-body");
    var request = ++previewRequest;
    function current() {
      return request === previewRequest && document.getElementById("earendel-file-body") === body;
    }
    if (previewController) previewController.abort();
    function showPlayer(kind) {
      body.textContent = "";
      body.appendChild(mediaPlayer(kind, url, name));
    }
    if (kind === "video" || kind === "audio") {
      showPlayer(kind);
      return;
    }
    var controller = new AbortController();
    previewController = controller;
    var timer;
    function received() {
      clearTimeout(timer);
      timer = setTimeout(function () { controller.abort(); }, 30000);
    }
    body.textContent = t("Caricamento…");
    received();
    fetch(url, { credentials: "include", signal: controller.signal })
      .then(function (response) {
        if (!current()) return;
        if (!response.ok) {
          var failure = new Error("file");
          failure.status = response.status;
          throw failure;
        }
        var type = response.headers.get("content-type") || "";
        var kind = playerKind({ content_type: type });
        if (kind) {
          controller.abort();
          showPlayer(kind);
          return;
        }
        if (response.body) {
          received();
          var stream = response.body.pipeThrough(new TransformStream({
            transform: function (bytes, output) { received(); output.enqueue(bytes); }
          }));
          response = new Response(stream, { headers: response.headers });
        }
        if (type.indexOf("image/") === 0) {
          return response.blob().then(function (blob) {
            if (!current()) return;
            var image = document.createElement("img");
            image.alt = name || "";
            image.src = URL.createObjectURL(blob);
            image.style.maxWidth = "100%";
            body.textContent = "";
            body.appendChild(image);
          });
        }
        return response.text().then(function (text) {
          if (!current()) return;
          // Bytes that are not text (a PDF, an archive) are not dumped into the pane; the person
          // gets a short sentence and the file's download. A known binary type (PDF, archives,
          // office files, media) never is text; a text type always is (a Latin-1 CSV decodes with a
          // few U+FFFD); any other type is text unless it has a NUL or is over a tenth undecodable.
          if (binaryType(type) || (!textType(type) && binary(text.slice(0, 4096)))) {
            body.textContent = t("Questo file non si può mostrare qui.") + "\n\n";
            var link = document.createElement("a");
            link.href = url + (url.indexOf("?") === -1 ? "?" : "&") + "attachment=true";
            link.setAttribute("download", name || "");
            link.textContent = t("Scarica {{name}}", {name: name || "File"});
            link.style.cssText = "color:inherit;text-decoration:underline;font:600 15px/1.4 system-ui,sans-serif";
            body.appendChild(link);
            return;
          }
          var native = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.earendelAttachmentDocument;
          if (native && text.length <= 10 * 1024 * 1024) {
            var files = window.__earendelProjectFiles;
            var path = files && files.chat === chatId() && Array.isArray(files.files) && files.files.includes(name) ? name : "";
            native.postMessage({name: name || "File", text: text, path: path,
              html: /\.html?$/i.test(name || "") || /^text\/html\b/i.test(type)});
            closeAttachment();
            return;
          }
          body.textContent = text;
        });
      })
      .catch(function (error) {
        if (!current()) return;
        var status = error && error.status;
        if (typeof console !== "undefined" && console.warn) console.warn("earendel: file preview failed", url, status || error);
        body.textContent = status ? t("Non sono riuscito ad aprire il file (HTTP {{status}}).", {status: status}) : t("Non sono riuscito ad aprire il file.");
      }).finally(function () {
        clearTimeout(timer);
        if (previewController === controller) previewController = null;
      });
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
})();

// The file dialog opens on its preview (live 2026-11-30: the chip of a PDF the chat made opened Open
// WebUI's dialog on «Content», which said «No content», because the tool stores the file and no
// extracted text; the PDF showed only under «Preview»). When an open dialog's first tab shows «No
// content» and the dialog has the Content/Preview tab bar, the Preview tab is pressed, once per opening:
// the person may still go back to Content. A file with extracted text keeps Open WebUI's own tab.
(function () {
  if (typeof window === "undefined" || typeof document === "undefined") return;
  function tabBar(node) {
    for (var depth = 0; node && depth < 8; depth++, node = node.parentElement) {
      var bar = node.previousElementSibling;
      if (bar && bar.childElementCount === 2 && bar.children[0].tagName === "BUTTON" && bar.children[1].tagName === "BUTTON") return bar;
    }
    return null;
  }
  var DIALOG = 'div.modal[role="dialog"]';
  // Only the dialogs the page just changed in, when the shared watcher says which (no document-wide
  // scan while an answer streams, audit 2026-11-29).
  function check(added) {
    var hub = window.__earendelDom;
    var dialogs = hub && hub.within && added ? hub.within(added, DIALOG) : document.querySelectorAll(DIALOG);
    for (var i = 0; i < dialogs.length; i++) {
      var nodes = dialogs[i].querySelectorAll("*");
      for (var j = 0; j < nodes.length; j++) {
        var node = nodes[j];
        if (node.childElementCount !== 0 || (node.textContent || "").trim() !== "No content") continue;
        var bar = tabBar(node);
        if (!bar || bar.dataset.earendelPreviewOpened) continue;
        bar.dataset.earendelPreviewOpened = "1";
        bar.children[1].click();
      }
    }
  }
  if (window.__earendelDom) window.__earendelDom.on(check);
  else if (typeof MutationObserver === "function" && document.documentElement) {
    new MutationObserver(function () { check(null); }).observe(document.documentElement, { childList: true, subtree: true });
  }
})();

(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  fetch("/earendel/task-loop", { credentials: "same-origin" })
    .then(function (response) {
      if (!response.ok) clicker();
    })
    .catch(function () {
      clicker();
    });

  function clicker() {
  var counts = {};
  var lastClick = 0;
  var limit = 6;

  function prose(container) {
    var text = "";
    var blocks = container.querySelectorAll(".markdown-prose");
    for (var i = 0; i < blocks.length; i++) {
      if (blocks[i].closest("details")) continue;
      text += " " + (blocks[i].innerText || "");
    }
    return text.replace(/\s+/g, " ").trim();
  }

  function questionKey() {
    var bubbles = document.querySelectorAll(".chat-user");
    var last = bubbles[bubbles.length - 1];
    var text = last ? (last.innerText || "").replace(/\s+/g, " ").trim() : location.pathname;
    return location.pathname + "|" + text.slice(0, 180);
  }

  setInterval(function () {
    var button = document.getElementById("continue-response-button");
    if (!button) return;
    var boxes = document.querySelectorAll("#response-content-container");
    var last = boxes[boxes.length - 1];
    if (!last) return;
    var raw = (last.innerText || "").replace(/\s+/g, " ");
    if (raw.indexOf("search_web") === -1 && raw.indexOf("write_file") === -1) return;
    if (prose(last).length > 24) return;
    var key = questionKey();
    var used = counts[key] || 0;
    if (used >= limit) return;
    var now = Date.now();
    if (now - lastClick < 4000) return;
    counts[key] = used + 1;
    lastClick = now;
    button.click();
  }, 1200);
  }
})();

// Ragionamento in the composer, beside the model: on or off, and how Arc reasons. Saved per chat (a
// new chat starts from the last choice). Every chat request carries the choice in X-Earendel-Thinking;
// the host copies it into the body and the chat filter applies it (context_budget.apply_chat_thinking),
// with no cap on how far the model thinks (founder, 2026-11-29). The rows are what the selected model
// really has (GET /earendel/reasoning, earendel_core::thinking): Automatico and On for a model with
// only on and off (Off is the switch), or its own named efforts, sent as "effort:<value>". The chat's
// old token levels (Rapido…Profondo) are no longer offered; a choice stored with one is Automatico.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var english = (typeof window !== "undefined" && window.__earendelEnglish) || function () { return false; };
  var AUTO = { id: "auto", name: t("Automatico"), hint: t("pensa quanto serve alla domanda") };
  // Automatico: the person has not chosen, the host decides per message whether to reason
  // (chat_agent::adaptive_thinking_level). Acceso: it reasons as far as it needs.
  var ON = { id: "acceso", name: t("Acceso"), hint: t("ragiona sempre, quanto gli serve") };
  var FALLBACK = [AUTO, ON];
  // Levels of builds before 2026-11-29 (and this branch's first «Massimo»): they only capped thinking
  // and never turned it on, so a stored one is Automatico.
  var OLD = ["minimo", "basso", "medio", "alto", "massimo"];
  var table = null;  // {model id: {levels: [...]}} from the engine
  var LEVELS = FALLBACK;
  var PREFIX = "earendel-thinking:";
  var NEXT = "earendel-thinking-next";

  // The selected model. Open WebUI 0.11.4 keeps it in its own state: Chat.svelte reads
  // sessionStorage.selectedModels when a chat opens, removes it, and writes it back only on a send
  // (its reactive save skips chats started from home). So on a new chat the key is absent (live on
  // 37050e03a: the menu showed only Automatico and On for every model) and after a switch it can
  // name the model of the last send. The selector's button shows the model's name as /api/models
  // gives it (Earendel's names included): that name, found in the same list, is the model; the key
  // only when the name is not known.
  var named = {};  // name shown in the selector: [model ids]
  var namesAt = 0;
  var namesLoading = false;
  function loadNames() {
    if (namesLoading || Date.now() - namesAt < 5000) return;
    namesAt = Date.now();
    namesLoading = true;
    var token = "";
    try { token = localStorage.getItem("token") || ""; } catch (e) { /* none */ }
    try {
      Promise.resolve(window.fetch("/api/models", { headers: { Authorization: "Bearer " + token }, credentials: "same-origin" }))
        .then(function (r) { return r && r.ok && typeof r.json === "function" ? r.json() : null; })
        .then(function (body) {
          if (!body || !Array.isArray(body.data)) return;
          var found = {};
          body.data.forEach(function (m) {
            if (!m || typeof m.id !== "string" || typeof m.name !== "string") return;
            (found[m.name] = found[m.name] || []).push(m.id);
          });
          named = found;
        })
        .catch(function () { /* asked again later */ })
        .then(function () { namesLoading = false; });
    } catch (e) { namesLoading = false; }
  }
  function storedModel() {
    try {
      var list = JSON.parse(sessionStorage.getItem("selectedModels") || "[]");
      return Array.isArray(list) && typeof list[0] === "string" ? list[0] : "";
    } catch (error) { return ""; }
  }
  function shownName() {
    var button = typeof document.querySelector === "function" && document.querySelector('button[id^="model-selector-"][id$="-button"]');
    // Comparing models, the button says «name +N»: the first is the one the menu is for.
    return button ? String(button.textContent || "").trim().replace(/\s\+\d+$/, "") : "";
  }
  var missed = "";
  function selectedModel() {
    var stored = storedModel();
    var name = shownName();
    if (!name) return stored;
    var ids = named[name];
    // Not in the list (a model added or renamed since it was read): read it again, the key meanwhile.
    // A name that never is (Open WebUI's placeholder) is asked again only once it changes or a minute on.
    if (!ids) {
      if (name !== missed || Date.now() - namesAt > 60000) { missed = name; loadNames(); }
      return stored;
    }
    return ids.indexOf(stored) >= 0 ? stored : ids[0];
  }
  // The selector shows a model whose name the list does not have yet: which model it is, is not known.
  function unresolved() {
    var name = shownName();
    return !!name && !named[name];
  }
  // The selected model's levels in words, off left to the switch; the old four when it is not known.
  var MANAGED = { id: "auto", name: t("Gestito dal modello"), hint: t("usa il livello predefinito del provider") };
  function planModel(model) { return typeof model === "string" && model.indexOf("cloud/chatgpt/") === 0; }
  function canTurnOff(model) {
    var row = table && table[model];
    return !!(row && Array.isArray(row.levels) && row.levels.some(function (l) { return l && l.id === "spento"; }));
  }
  function levelsOf(model) {
    var row = table && table[model];
    if (!row || !Array.isArray(row.levels)) return planModel(model) ? [MANAGED] : FALLBACK;
    var en = english();
    return [planModel(model) ? MANAGED : AUTO].concat(row.levels.filter(function (l) { return l && l.id && l.id !== "spento"; }).map(function (l) {
      return { id: String(l.id), name: en ? l.en : l.it, hint: en ? l.hint_en : l.hint_it };
    }));
  }
  function normal(id) { return OLD.indexOf(id) >= 0 ? "auto" : id; }
  function known(id) {
    // Automatico and On are always known; a model's named effort once the table says so.
    if (id === "auto" || id === "acceso") return true;
    return !!table && Object.keys(table).some(function (m) { return levelsOf(m).some(function (l) { return l.id === id; }); });
  }
  // The nearest level `to` has for a level of `from` (a chat that changes model): the same id when it
  // has it, else the one at the same share of the way from its least to its most (thinking.rs `nearest`).
  function nearest(to, from, id) {
    if (id === "auto" || to.some(function (l) { return l.id === id; })) return id;
    // On, on a model with named efforts: Automatico decides per message; an effort, on a model with
    // only on and off: On.
    if (id === "acceso") return "auto";
    if (!to.some(function (l) { return l.id !== "auto" && l.id !== "acceso"; })) return to.some(function (l) { return l.id === "acceso"; }) ? "acceso" : "auto";
    var mine = from.filter(function (l) { return l.id !== "auto"; });
    var theirs = to.filter(function (l) { return l.id !== "auto"; });
    var at = mine.map(function (l) { return l.id; }).indexOf(id);
    if (at < 0 || !theirs.length) return "auto";
    var share = mine.length <= 1 ? 1 : at / (mine.length - 1);
    return theirs[Math.round(share * (theirs.length - 1))].id;
  }
  window.__earendelThinkingNearest = nearest;
  // The model the composer shows, for the other sections that need it (the cloud-project notice).
  window.__earendelSelectedModel = selectedModel;

  function chatId() {
    var match = String(location.pathname || "").match(/^\/c\/([A-Za-z0-9-]{1,64})/);
    return match ? match[1] : "";
  }
  function read(key) {
    try {
      var value = JSON.parse(localStorage.getItem(key) || "null");
      if (value && typeof value.on === "boolean" && typeof value.level === "string") {
        // final26 saved its default (alto) for every chat it opened: only a picked level is a choice.
        if (value.level === "alto" && value.picked !== true) return { on: value.on, level: "auto" };
        value.level = normal(value.level);
        if (known(value.level)) return value;
      }
    } catch (error) { /* default */ }
    return null;
  }
  function write(key, value) {
    try { localStorage.setItem(key, JSON.stringify(value)); } catch (error) { /* stays for this page */ }
  }
  // Nothing chosen: the selected model's line of the engine's table (chat_default; Automatico today).
  function fallback() {
    var row = table && table[selectedModel()];
    var level = row && typeof row.chat_default === "string" ? row.chat_default : "auto";
    if (level === "spento") return { on: false, level: "auto" };
    return { on: true, level: known(level) ? level : "auto" };
  }
  function planChoiceKey(model, id) { return "earendel-thinking-plan:" + model + ":" + (id || "next"); }
  function current(model) {
    model = model || selectedModel();
    if (planModel(model)) {
      var choice = read(planChoiceKey(model, chatId())) || read(planChoiceKey(model));
      if (choice && (!choice.on ? canTurnOff(model) : levelsOf(model).some(function (l) { return l.id === choice.level; }))) return choice;
      return { on: true, level: "auto" };
    }
    var id = chatId();
    return (id && read(PREFIX + id)) || read(NEXT) || fallback();
  }
  function stored(key) {
    try { return localStorage.getItem(key); } catch (error) { return null; }
  }
  function choose(value) {
    value = { on: value.on, level: value.level, picked: true };
    if (planModel(selectedModel())) {
      if (chatId()) write(planChoiceKey(selectedModel(), chatId()), value);
      write(planChoiceKey(selectedModel()), value);
      paint();
      return;
    }
    var id = chatId();
    if (id) write(PREFIX + id, value);
    write(NEXT, value);
    paint();
  }
  function level(id) {
    return LEVELS.filter(function (l) { return l.id === id; })[0] || AUTO;
  }
  // What a request for `model` carries, checked at the moment it is sent (audit 2026-11-29: a level
  // the model does not have went out between a change of model and the next repair, and a stored
  // effort before the table loaded). With the table known it is always one of the model's own levels
  // or Automatico: a level it lacks becomes its nearest, Off on a model that cannot stop thinking is
  // On. Without the table (the engine never answered) only the rows the menu shows can be chosen:
  // Automatico, On and Off, which the engine maps for every model (thinking.rs `apply`).
  function header(model) {
    var value = current(model);
    if (planModel(model) && value.on && value.level === "auto") return null;
    var row = table && table[model];
    var levels = row && Array.isArray(row.levels) ? row.levels.map(function (l) { return l && l.id; }) : null;
    if (!value.on) return !levels || levels.indexOf("spento") >= 0 ? "spento" : "acceso";
    // A model the table does not list has the menu's own rows (Automatico, On): a named effort known
    // from another model is never sent to it.
    var id = value.level;
    var own = levelsOf(model);
    if (!own.some(function (l) { return l.id === id; })) id = nearest(own, LEVELS, id);
    if (id === "auto" || id === "acceso") return id;
    return "effort:" + id;
  }

  // The engine's table, once and then every minute (a model downloaded or chosen with «Usa per»).
  var tableAt = 0;
  var failedAt = 0;
  var loading = null;
  function loadTable(force) {
    if (loading) return loading;
    if (!force && Date.now() - tableAt < 60000) return Promise.resolve();
    tableAt = Date.now();
    var token = "";
    try { token = localStorage.getItem("token") || ""; } catch (e) { /* none */ }
    try {
      loading = Promise.resolve(original.call(window, "/earendel/reasoning", { headers: { Authorization: "Bearer " + token }, credentials: "same-origin", signal: AbortSignal.timeout(3000) }))
        .then(function (r) { return r && r.ok && typeof r.json === "function" ? r.json() : null; })
        .then(function (body) {
          if (body && body.models && typeof body.models === "object") { table = body.models; follow(true); }
          else retrySoon();
        })
        .catch(retrySoon)
        .then(function () { loading = null; });
      return loading;
    } catch (e) { retrySoon(); return Promise.resolve(); }
  }
  // Not known yet: asked again in 5 s, not a minute later (and not every second where it never answers).
  function retrySoon() {
    tableAt = Date.now() - 55000;
    failedAt = Date.now();
  }
  // Before a chat request: the table, asked now if it is not known (unless it failed in the last
  // 5 s), waited for at most READY_MS. A status call to the host, never the model's answer.
  var READY_MS = 3000;
  function ready() {
    if (table) return Promise.resolve();
    if (!loading && failedAt && Date.now() - failedAt < 5000) return Promise.resolve();
    var asked = loading || loadTable(true);
    if (typeof setTimeout !== "function") return asked;
    return Promise.race([asked, new Promise(function (resolve) { setTimeout(resolve, READY_MS); })]);
  }
  // The model the request is for: its body's own (Open WebUI writes it), else the selector's.
  function modelOf(request) {
    try {
      return request.clone().text().then(function (text) {
        var body = JSON.parse(text || "{}");
        return body && typeof body.model === "string" && body.model ? body.model : selectedModel();
      }).catch(function () { return selectedModel(); });
    } catch (e) {
      return Promise.resolve(selectedModel());
    }
  }

  // The menu follows the selected model; a level it does not have becomes its nearest. That repair
  // also runs, once the table is known, for a chat opened on the same model with a level the model
  // lacks, so the label and what is sent agree.
  var shownModel = null;
  function follow(force) {
    var model = selectedModel();
    var changed = force || model !== shownModel;
    if (!changed && !table) return;
    var before = LEVELS;
    if (changed) {
      LEVELS = levelsOf(model);
      shownModel = model;
    }
    var value = current();
    // A level is repaired only for a known model: against the fallback rows of a model not yet known
    // (the table loaded before the names, live 2026-12-05) a saved effort became On, then Automatico.
    if (model && !unresolved() && value.level !== "auto" && !LEVELS.some(function (l) { return l.id === value.level; })) {
      var id = chatId();
      var moved = { on: value.on, level: nearest(LEVELS, before, value.level), picked: true };
      if (id) write(PREFIX + id, moved);
      write(NEXT, moved);
    }
    if (changed && menu) rebuild();
  }

  var original = window.fetch;
  window.fetch = function (input, init) {
    var url = new URL(input instanceof Request ? input.url : input, location.href);
    var method = String((init && init.method) || (input instanceof Request ? input.method : "GET")).toUpperCase();
    if (url.origin === location.origin && method === "POST" && /\/chat\/completions$/.test(url.pathname)) {
      var self = this;
      var request = new Request(input, init);
      return Promise.all([ready(), modelOf(request)]).then(function (got) {
        var headers = new Headers(request.headers);
        var chosen = header(got[1]);
        if (chosen) headers.set("X-Earendel-Thinking", chosen);
        else headers.delete("X-Earendel-Thinking");
        return original.call(self, new Request(request, { headers: headers }));
      });
    }
    return original.apply(this, arguments);
  };

  function style() {
    if (document.getElementById("earendel-thinking-style")) return;
    var parent = document.head || document.documentElement;
    if (!parent) return;
    var css = document.createElement("style");
    css.id = "earendel-thinking-style";
    css.textContent = [
      "#earendel-thinking{position:relative;display:flex;align-items:center;--fg:#1d1d1f;--muted:rgba(60,60,67,.62);--line:rgba(0,0,0,.09);--surface:#fff;--accent:#1f5f7a;--hover:rgba(0,0,0,.05)}",
      "html.dark #earendel-thinking{--fg:#f2f2f7;--muted:rgba(235,235,245,.6);--line:rgba(255,255,255,.12);--surface:#1c1c1e;--accent:#c7e6f3;--hover:rgba(255,255,255,.07)}",
      "#earendel-thinking .trigger{display:flex;align-items:center;gap:4px;border:0;background:transparent;color:var(--muted);border-radius:8px;padding:4px 6px 4px 8px;font:400 13px/1.2 system-ui,sans-serif;cursor:pointer;white-space:nowrap}",
      "#earendel-thinking .trigger:hover,#earendel-thinking .trigger:focus-visible{background:var(--hover);color:var(--fg)}",
      "#earendel-thinking-menu{--fg:#1d1d1f;--muted:rgba(60,60,67,.72);--line:rgba(0,0,0,.12);--surface:#ffffff;--accent:#1f5f7a;--hover:rgba(0,0,0,.05)}",
      "html.dark #earendel-thinking-menu{--fg:#f2f2f7;--muted:rgba(235,235,245,.7);--line:rgba(255,255,255,.14);--surface:#1c1c1e;--accent:#c7e6f3;--hover:rgba(255,255,255,.08)}",
      "#earendel-thinking-menu{position:fixed;z-index:2147483000;isolation:isolate;opacity:1;min-width:248px;padding:6px;border:1px solid var(--line);border-radius:12px;background-color:var(--surface);color:var(--fg);box-shadow:0 12px 36px rgba(0,0,0,.28);font:14px/1.3 system-ui,sans-serif;-webkit-backdrop-filter:none;backdrop-filter:none}",
      "#earendel-thinking-menu[hidden]{display:none}",
      "#earendel-thinking-menu .label{padding:6px 8px 4px;font:600 11px/1.4 system-ui,sans-serif;letter-spacing:.12em;color:var(--muted)}",
      "#earendel-thinking-menu .row{display:flex;align-items:center;gap:8px;width:100%;border:0;background:transparent;color:inherit;text-align:left;border-radius:8px;padding:7px 8px;font:inherit;cursor:pointer}",
      "#earendel-thinking-menu .row:hover,#earendel-thinking-menu .row:focus-visible{background:var(--hover)}",
      "#earendel-thinking-menu .row[disabled]{opacity:.45;cursor:default;background:transparent}",
      "#earendel-thinking-menu .row .name{flex:1}",
      "#earendel-thinking-menu .row .hint{display:block;color:var(--muted);font-size:12px}",
      "#earendel-thinking-menu .tick{width:14px;color:var(--accent);font-weight:600}",
      "#earendel-thinking-menu .switch{width:30px;height:18px;border-radius:9px;background:var(--line);position:relative;flex:none}",
      "#earendel-thinking-menu .switch::after{content:'';position:absolute;top:2px;left:2px;width:14px;height:14px;border-radius:50%;background:#fff;box-shadow:0 1px 2px rgba(0,0,0,.3)}",
      "#earendel-thinking-menu [aria-checked='true'] .switch{background:var(--accent)}",
      "#earendel-thinking-menu [aria-checked='true'] .switch::after{left:14px}",
      "html.dark #earendel-thinking-menu [aria-checked='true'] .switch::after{background:#1c1c1e}",
      "#earendel-thinking-menu hr{border:0;border-top:1px solid var(--line);margin:4px 2px}",
    ].join("\n");
    parent.appendChild(css);
  }

  function node(tag, className, text) {
    var item = document.createElement(tag);
    if (className) item.className = className;
    if (text !== undefined) item.textContent = text;
    return item;
  }

  var root = null;
  var trigger = null;
  var menu = null;
  var toggle = null;
  var rows = [];

  // Where the menu goes: above the button, its right edge on the button's, moved left, below or
  // made to scroll as needed so all of it stays inside the window (live on final22 it opened past
  // the window's edge). Sizes in CSS pixels; `margin` from every edge, `gap` from the button.
  function menuSpot(anchor, size, view) {
    var margin = 8, gap = 8;
    var width = Math.min(size.width, Math.max(0, view.width - 2 * margin));
    var height = Math.min(size.height, Math.max(0, view.height - 2 * margin));
    var left = Math.min(Math.max(margin, anchor.right - width), view.width - width - margin);
    var top = anchor.top - gap - height;
    if (top < margin) top = anchor.bottom + gap;
    if (top + height > view.height - margin) top = Math.max(margin, view.height - height - margin);
    return { left: Math.max(margin, left), top: top, maxHeight: height, scrolls: height < size.height };
  }
  window.__earendelThinkingSpot = menuSpot;

  function place() {
    if (!menu || !trigger || typeof trigger.getBoundingClientRect !== "function") return;
    menu.style.maxHeight = "";
    // Above the whole composer, its right edge on the button's: the field you write in stays clear.
    var box = trigger.getBoundingClientRect();
    var composer = document.getElementById("message-input-container");
    if (composer && typeof composer.getBoundingClientRect === "function") {
      var around = composer.getBoundingClientRect();
      box = { left: box.left, right: box.right, top: Math.min(box.top, around.top), bottom: Math.max(box.bottom, around.bottom) };
    }
    var spot = menuSpot(box, { width: menu.offsetWidth, height: menu.scrollHeight || menu.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight });
    menu.style.position = "fixed";
    menu.style.right = "auto";
    menu.style.bottom = "auto";
    menu.style.left = spot.left + "px";
    menu.style.top = spot.top + "px";
    menu.style.maxHeight = spot.maxHeight + "px";
    menu.style.overflowY = spot.scrolls ? "auto" : "";
  }

  function open(show) {
    if (!menu) return;
    if (show) menu.removeAttribute("hidden");
    else menu.setAttribute("hidden", "");
    trigger.setAttribute("aria-expanded", show ? "true" : "false");
    if (show) place();
  }
  function isOpen() { return !!menu && menu.getAttribute("hidden") === null; }

  function build() {
    root = node("div");
    root.id = "earendel-thinking";
    trigger = node("button", "trigger");
    trigger.type = "button";
    trigger.setAttribute("aria-haspopup", "menu");
    trigger.addEventListener("click", function (event) {
      event.preventDefault();
      event.stopPropagation();
      open(!isOpen());
    });
    // Its own layer on <body>, not inside the composer: opaque, above everything (Open WebUI's
    // suggestions included), never inheriting the composer's transparency (final26).
    menu = node("div", "menu");
    menu.id = "earendel-thinking-menu";
    menu.setAttribute("role", "menu");
    menu.setAttribute("aria-label", t("Ragionamento"));
    menu.setAttribute("hidden", "");
    menu.addEventListener("click", function (event) { event.stopPropagation(); });
    menu.appendChild(node("div", "label", t("OPZIONI")));
    toggle = node("button", "row");
    toggle.type = "button";
    toggle.setAttribute("role", "menuitemcheckbox");
    toggle.appendChild(node("span", "name", t("Ragionamento")));
    toggle.appendChild(node("span", "switch"));
    toggle.addEventListener("click", function (event) {
      event.preventDefault();
      var value = current();
      choose({ on: !value.on, level: value.level });
    });
    menu.appendChild(toggle);
    menu.appendChild(node("hr"));
    menu.appendChild(node("div", "label", t("QUANTO RAGIONA")));
    rebuild();
    root.appendChild(trigger);
    (document.body || root).appendChild(menu);
    document.addEventListener("click", function () { if (isOpen()) open(false); });
    window.addEventListener("resize", function () { if (isOpen()) place(); });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && isOpen()) { open(false); trigger.focus(); }
    });
  }

  // One row per level of the selected model.
  function rebuild() {
    rows.forEach(function (row) { if (row.parentElement) row.parentElement.removeChild(row); });
    rows = LEVELS.map(function (l) {
      var row = node("button", "row");
      row.type = "button";
      row.setAttribute("role", "menuitemradio");
      var name = node("span", "name", l.name);
      name.appendChild(node("span", "hint", l.hint));
      row.appendChild(name);
      row.appendChild(node("span", "tick"));
      row.addEventListener("click", function (event) {
        event.preventDefault();
        choose({ on: true, level: l.id });
        open(false);
      });
      menu.appendChild(row);
      return row;
    });
    paint();
  }

  function paint() {
    if (!root) return;
    var value = current();
    var chosen = level(value.level);
    trigger.textContent = value.on ? chosen.name : t("Spento");
    trigger.appendChild(node("span", "", "⌄"));
    trigger.title = value.on ? t("Ragionamento: {{name}} ({{hint}})", {name: chosen.name, hint: chosen.hint}) : t("Richiede il livello di ragionamento più basso del modello");
    trigger.setAttribute("aria-label", trigger.title);
    if (planModel(selectedModel()) && !canTurnOff(selectedModel())) {
      toggle.setAttribute("disabled", "");
      toggle.setAttribute("aria-checked", "mixed");
    } else {
      toggle.removeAttribute("disabled");
      toggle.setAttribute("aria-checked", value.on ? "true" : "false");
    }
    rows.forEach(function (row, index) {
      var picked = value.on && LEVELS[index].id === value.level;
      row.setAttribute("aria-checked", picked ? "true" : "false");
      row.lastChild.textContent = picked ? "✓" : "";
      if (value.on) row.removeAttribute("disabled");
      else row.setAttribute("disabled", "");
    });
  }

  // An Open WebUI anchor that stopped matching (a new release renamed a class): said once in the
  // console with the control's name, and the control is shown in a fallback place (audit 2026-11-29).
  var warned = {};
  function missing(control, selector) {
    if (warned[control]) return;
    warned[control] = true;
    if (typeof console !== "undefined" && console.warn) console.warn("earendel: " + control + ": Open WebUI's " + selector + " not found; shown in a fallback place");
  }

  // Beside Open WebUI 0.11.4's model selector (MessageInput.svelte: the composer's "self-end" group
  // starts with it); the composer re-renders, so the control is put back when it goes missing. When
  // the group is gone for MISSES checks in a row (not a re-render), the control goes at the end of
  // the composer, so the level that is sent stays in sight, and returns beside the model when the
  // group does. The table and the repair of a lacking level never depend on where it is drawn.
  var MISSES = 3;
  var misses = 0;
  function ensure() {
    loadTable();
    follow(false);
    var container = document.getElementById("message-input-container");
    if (!container) return;
    var group = container.querySelector("div.self-end");
    var model = group && group.firstElementChild;
    style();
    if (!root) build();
    var id = chatId();
    // A chat's stored choice is never replaced while the table that may know it is still loading.
    if (id && !planModel(selectedModel()) && !read(PREFIX + id) && (table || stored(PREFIX + id) === null)) write(PREFIX + id, current());
    if (model) {
      misses = 0;
      if (root.parentElement !== group || root.previousElementSibling !== model) group.insertBefore(root, model.nextSibling);
    } else if (++misses >= MISSES) {
      missing("Ragionamento", "div.self-end (the model selector's group in #message-input-container)");
      if (root.parentElement !== container) container.appendChild(root);
    }
    paint();
  }
  setInterval(ensure, 1000);
  if (document.readyState !== "loading") ensure();
  else document.addEventListener("DOMContentLoaded", ensure);

  // The engine records who answered each earendel_turn, including local fallbacks.
  // Local replies also report their applied reasoning level.
  // Kept in localStorage once known, since the engine keeps only its last 200 turns.
  var SAID = "earendel-level:";
  var asked = {};
  function levelName(id) {
    var en = english();
    var rows = [];
    if (table) Object.keys(table).forEach(function (m) { rows = rows.concat(table[m].levels || []); });
    var found = rows.filter(function (l) { return l && l.id === id; })[0];
    if (found) return en ? found.en : found.it;
    var fixed = { spento: t("Spento"), acceso: t("Acceso"), auto: t("Automatico") };
    var old = FALLBACK.filter(function (l) { return l.id === id; })[0];
    return fixed[id] || (old && old.name) || id;
  }
  function label(box, record) {
    // The client may still display the model it selected before the host routed the turn.
    var heading = box.querySelector && box.querySelector("#response-message-model-name");
    var actual = "";
    if (record.provider && record.model) {
      actual = record.model + " · " + record.provider;
    } else if (record.slot && record.model) {
      var quant = String(record.quant || "").replace(/^(Q\d+)_0$/i, "$1");
      actual = record.slot + " · " + record.model + (quant ? " " + quant : "");
    }
    if (heading && actual && heading.textContent !== actual) heading.textContent = actual;
    var answer = box.getElementsByClassName("chat-assistant")[0];
    var name = answer && answer.previousElementSibling;
    if (!name) return;
    var mark = name.getElementsByClassName("earendel-level")[0];
    if (!record.level) {
      if (mark) name.removeChild(mark);
      return;
    }
    if (!mark) {
      mark = document.createElement("span");
      mark.className = "earendel-level";
      mark.style.cssText = "font-weight:400;opacity:.6;font-size:.85em;margin-left:.35em";
      name.appendChild(mark);
    }
    var text = t("ragionamento: {{level}}", {level: levelName(record.level)});
    if (mark.textContent !== text) mark.textContent = text;
    mark.title = record.model ? t("{{model}}, ragionamento: {{level}}", {model: record.model, level: levelName(record.level)}) : text;
  }
  function answers() {
    var boxes = document.querySelectorAll ? document.querySelectorAll("[id^='message-']") : [];
    var wanted = [];
    var recheck = [];
    Array.prototype.forEach.call(boxes, function (box, index) {
      if (!box.getElementsByClassName || !box.getElementsByClassName("chat-assistant")[0]) return;
      var id = String(box.id).slice("message-".length);
      var saved = null;
      try { saved = JSON.parse(localStorage.getItem(SAID + id) || "null"); } catch (e) { saved = null; }
      var seen = asked[id] || (asked[id] = { at: 0, times: 0 });
      if (saved && (saved.level || saved.provider)) {
        label(box, saved);
        // Tool rounds may change the answering model under the same message ID.
        // Keep the cached heading through redraws, eviction, and failed reads.
        if (Date.now() - seen.at >= 60000) recheck.push(id);
        return;
      }
      // Older answers may have no engine record.
      // A cold model can take longer to load than the initial polls. When the answer first
      // appears, look again even if the empty bubble already used all three attempts.
      var content = !seen.hasAnswer && box.querySelector && box.querySelector("#response-content-container");
      if (content && String(content.textContent || "").trim()) {
        seen = { at: 0, times: 0, hasAnswer: true };
      }
      asked[id] = seen;
      if (seen.times < 3 && Date.now() - seen.at > 15000) wanted.push(id);
      // The newest reply can remain in the project queue longer than the initial probes.
      else if (index === boxes.length - 1 && Date.now() - seen.at >= 60000) recheck.push(id);
    });
    wanted = wanted.concat(recheck.sort(function (a, b) { return asked[a].at - asked[b].at; })).slice(0, 50);
    if (!wanted.length) return;
    var requestedAt = Date.now();
    wanted.forEach(function (id) { asked[id].at = requestedAt; asked[id].times++; });
    var token = "";
    try { token = localStorage.getItem("token") || ""; } catch (e) { /* none */ }
    try {
      Promise.resolve(original.call(window, "/earendel/reasoning/applied?turn=" + wanted.map(encodeURIComponent).join(","), { headers: { Authorization: "Bearer " + token }, credentials: "same-origin" }))
        .then(function (r) { return r && r.ok && typeof r.json === "function" ? r.json() : null; })
        .then(function (body) {
          var turns = (body && body.turns) || {};
          Object.keys(turns).forEach(function (id) {
            if (!asked[id] || asked[id].at !== requestedAt) return;
            var record = turns[id];
            if (!record || !(record.level || record.provider)) return;
            write(SAID + id, { model: record.model || "", slot: record.slot, quant: record.quant, level: record.level, provider: record.provider, id: record.id });
            var box = document.getElementById("message-" + id);
            if (box) label(box, turns[id]);
          });
        })
        .catch(function () { /* said later */ });
    } catch (e) { /* said later */ }
  }
  window.__earendelThinkingAnswers = answers;
  setInterval(answers, 2000);
})();

// Italian for the chat. Open WebUI 0.11.4's it-IT file leaves these strings empty, so the page
// showed them in English ("Attach Notes" in the + menu, live test on final5). They come from the
// chat page's own component (composer, + menu, header, message actions), plus Earendel's own words
// where Open WebUI's differ; exact matches only, and
// {{name}} stands for a value. Text, title, aria-label and placeholder are translated in place.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var IT = {
    // Earendel calls a conversation a session, as the sidebar does: Open WebUI's own Italian
    // "Nuova chat" (header, shortcut list) reads "Nuova sessione" too.
    "Nuova chat": "Nuova sessione",
    "New Chat": "Nuova sessione",
    "Access prohibited": "Accesso negato",
    "Add Terminal": "Aggiungi terminale",
    "Add to favorites": "Aggiungi ai preferiti",
    "Add your Open Terminal URL and API key in Settings → Integrations.": "Aggiungi l’indirizzo e la chiave di Open Terminal in Impostazioni → Integrazioni.",
    "App navigation": "Navigazione dell’app",
    "Are you sure you want to delete this?": "Vuoi davvero eliminarlo?",
    "Ask for approval": "Chiedi conferma",
    "Attach Notes": "Allega note",
    "Auth required": "Accesso richiesto",
    "Available Skills": "Competenze disponibili",
    "Change folder icon": "Cambia icona della cartella",
    "Chat Conversation": "Conversazione",
    "Chat ID": "ID della sessione",
    "Chat Menu": "Menu della sessione",
    "Chat Variables": "Variabili della sessione",
    "Chat Variables have conflicting model definitions": "Le variabili della sessione hanno definizioni di modello in conflitto",
    "Chat actions": "Azioni della sessione",
    "Chat archived.": "Sessione archiviata.",
    "Chat deleted.": "Sessione eliminata.",
    "Chat forked": "Sessione duplicata",
    "Chat history": "Cronologia",
    "Chat is too short to compact": "La sessione è troppo breve per essere compattata",
    "Chat moved successfully": "Sessione spostata",
    "Clear search": "Cancella la ricerca",
    "Click to connect": "Fai clic per collegare",
    "Close Sidebar": "Chiudi la barra laterale",
    "Close chat controls": "Chiudi i controlli della sessione",
    "Close embed": "Chiudi l’anteprima",
    "Close terminal": "Chiudi il terminale",
    "Compacting context": "Compatto il contesto",
    "Compacting context...": "Compatto il contesto…",
    "Confirm Prompt from Embed": "Conferma il messaggio dall’anteprima",
    "Connection lost. Reconnecting...": "Connessione persa. Mi ricollego…",
    "Content matches": "Corrispondenze nel contenuto",
    "Context compacted": "Contesto compattato",
    "Context compaction failed": "Compattazione del contesto non riuscita",
    "Context compaction is disabled": "La compattazione del contesto è disattivata",
    "Context usage": "Uso del contesto",
    "Conversation saved successfully": "Sessione salvata",
    "Copy Path": "Copia il percorso",
    "Date Modified": "Data di modifica",
    "Delete all contents inside this folder": "Elimina tutto il contenuto della cartella",
    "Delete {{name}}": "Elimina {{name}}",
    "Deleted 1 of {{total}} items": "Eliminato 1 elemento su {{total}}",
    "Deleted {{ok}} of {{total}} items": "Eliminati {{ok}} elementi su {{total}}",
    "Diff settings": "Impostazioni del confronto",
    "Disable Code Interpreter": "Disattiva l’interprete di codice",
    "Disconnect OAuth": "Scollega OAuth",
    "Dismiss notification": "Chiudi la notifica",
    "Download failed": "Download non riuscito",
    "Drop files here": "Trascina qui i file",
    "Drop to upload": "Rilascia per caricare",
    "Empty message": "Messaggio vuoto",
    "End call": "Termina la chiamata",
    "Error previewing file: {{error}}": "Errore nell’anteprima del file: {{error}}",
    "Expand input": "Espandi il campo",
    "Extracted text lines": "Righe di testo estratte",
    "Extracting text and comparing…": "Estraggo il testo e confronto…",
    "Failed to archive chat.": "Impossibile archiviare la sessione.",
    "Failed to create chat": "Impossibile creare la sessione",
    "Failed to disconnect": "Impossibile scollegare",
    "Failed to extract content from the file.": "Impossibile estrarre il contenuto del file.",
    "Failed to extract content from the file: {{error}}": "Impossibile estrarre il contenuto del file: {{error}}",
    "Failed to fork chat": "Impossibile duplicare la sessione",
    "Failed to load chat preview": "Anteprima della sessione non disponibile",
    "Failed to load folder": "Impossibile caricare la cartella",
    "Failed to move chat": "Impossibile spostare la sessione",
    "Failed to save chat variables": "Impossibile salvare le variabili della sessione",
    "Failed to search files": "Ricerca nei file non riuscita",
    "File browser": "File",
    "File differences": "Differenze tra i file",
    "File name": "Nome del file",
    "Filename matches": "Corrispondenze nel nome",
    "Folder options": "Opzioni della cartella",
    "Fork chat": "Duplica la sessione",
    "Forking chat...": "Duplico la sessione…",
    "Full access": "Accesso completo",
    "Generate message pair": "Genera una coppia di messaggi",
    "Get information on {{name}} in the UI": "Mostra le informazioni su {{name}}",
    "Hide Hidden Files": "Nascondi i file nascosti",
    "Hide whitespace": "Nascondi gli spazi",
    "License Error": "Errore di licenza",
    "Model not found": "Modello non trovato",
    "More Options": "Altre opzioni",
    "Moved {{name}}": "{{name}} spostato",
    "New File": "Nuovo file",
    "New chat": "Nuova sessione",
    "Next page": "Pagina successiva",
    "Next version": "Versione successiva",
    "No sources found": "Nessuna fonte trovata",
    "No Terminal connection configured.": "Nessun terminale collegato.",
    "No chat history": "Nessuna cronologia",
    "No chat to compact": "Nessuna sessione da compattare",
    "No chat to fork": "Nessuna sessione da duplicare",
    "No conversation to save": "Nessuna sessione da salvare",
    "No files in this knowledge base.": "Nessun file in questa raccolta.",
    "No files yet. Upload files or run Python code to create them.": "Ancora nessun file. Caricane uno o esegui del codice Python per crearne.",
    "No matches": "Nessuna corrispondenza",
    "No notes found": "Nessuna nota trovata",
    "No servers detected": "Nessun server trovato",
    "No skills found": "Nessuna competenza trovata",
    "No text differences": "Nessuna differenza nel testo",
    "Nothing to compact": "Niente da compattare",
    "OAuth session disconnected": "Sessione OAuth scollegata",
    "Open Folder": "Apri la cartella",
    "Open link": "Apri il link",
    "Open Sidebar": "Apri la barra laterale",
    "Open in new tab": "Apri in una nuova scheda",
    "Open terminal": "Apri il terminale",
    "Parent message not found": "Messaggio precedente non trovato",
    "Path copied": "Percorso copiato",
    "Please connect all required integrations before sending a message": "Collega le integrazioni richieste prima di inviare un messaggio",
    "Preparing download...": "Preparo il download…",
    "Previous message": "Messaggio precedente",
    "Previous page": "Pagina precedente",
    "Previous version": "Versione precedente",
    "Pyodide file browser": "File di Pyodide",
    "Queued messages": "Messaggi in coda",
    "Read only": "Sola lettura",
    "Read-only": "Sola lettura",
    "Reconnected": "Ricollegato",
    "Remove file": "Rimuovi il file",
    "Remove File": "Rimuovi il file",
    "Remove from favorites": "Rimuovi dai preferiti",
    "Renamed to {{name}}": "Rinominato in {{name}}",
    "Run tools without asking for approval.": "Usa gli strumenti senza chiedere conferma.",
    "Save Chat": "Salva la sessione",
    "Screen Share": "Condivisione schermo",
    "Scroll to Top": "Torna all’inizio",
    "Scroll to bottom": "Vai alla fine",
    "search for archived chats": "cerca nelle sessioni archiviate",
    "search for folders": "cerca nelle cartelle",
    "search for pinned chats": "cerca nelle sessioni fissate",
    "search for shared chats": "cerca nelle sessioni condivise",
    "Search Notes": "Cerca nelle note",
    "Search files and contents": "Cerca nei file e nel contenuto",
    "Search skills": "Cerca competenze",
    "Select a conversation to preview": "Scegli una sessione da vedere in anteprima",
    "Select All": "Seleziona tutto",
    "Select {{modelName}} model": "Scegli il modello {{modelName}}",
    "Select {{name}}": "Seleziona {{name}}",
    "Selected model: {{modelName}}": "Modello scelto: {{modelName}}",
    "Selected models define incompatible Chat Variables.": "I modelli scelti definiscono variabili della sessione incompatibili.",
    "Send now": "Invia ora",
    "Show Files": "Mostra i file",
    "Show Hidden Files": "Mostra i file nascosti",
    "Skip to main content": "Vai al contenuto principale",
    "Start a new conversation": "Inizia una nuova sessione",
    "Start the chat to use this terminal.": "Inizia la sessione per usare questo terminale.",
    "Stop before each tool call until you allow or deny it.": "Fermati prima di ogni strumento finché non lo consenti o lo neghi.",
    "Stop camera": "Ferma la fotocamera",
    "Submit answers": "Invia le risposte",
    "Suggested prompts": "Messaggi suggeriti",
    "Switch camera": "Cambia fotocamera",
    "This folder is empty": "Questa cartella è vuota",
    "Toggle 1 source": "Mostra o nascondi 1 fonte",
    "Toggle status history": "Mostra o nascondi gli stati precedenti",
    "Toggle {{COUNT}} sources": "Mostra o nascondi {{COUNT}} fonti",
    "Tool Permissions": "Permessi degli strumenti",
    "Trial License": "Licenza di prova",
    "Try Again": "Riprova",
    "Type your answer": "Scrivi la tua risposta",
    "Unread": "Da leggere",
    "Upload Folder": "Carica una cartella",
    "Upload failed": "Caricamento non riuscito",
    "Uploading...": "Caricamento…",
    "Use Web Search?": "Usare la ricerca sul web?",
    "Wait for the current response to finish before compacting.": "Aspetta la fine della risposta prima di compattare.",
    "Wait for the current response to finish before forking.": "Aspetta la fine della risposta prima di duplicare.",
    "Waiting for upload": "In attesa del caricamento",
    "Waiting for upload...": "In attesa del caricamento…",
    "You do not have permission to upload web content.": "Non hai il permesso di caricare contenuti dal web.",
    "Your query will be sent to the configured web search provider.": "La ricerca verrà inviata al servizio di ricerca web configurato.",
    "model profile": "profilo del modello",
    "out of": "su",
    "tasks completed": "attività completate",
    "{{COUNT}} Available Skills": "{{COUNT}} competenze disponibili"
  };
  // Sentences Open WebUI 0.11.4 uses only as an aria-label (FileEntryRow, ModelItem, Selector,
  // Placeholder). As visible text they would match anything that starts alike (a file called
  // «Select all rows.sql»), so they are translated as a title, aria-label or placeholder only.
  var LABELS = ["Select {{name}}", "Select {{modelName}} model", "Selected model: {{modelName}}", "Get information on {{name}} in the UI"];
  var exact = {};
  var patterns = [];
  Object.keys(IT).forEach(function (key) {
    if (key.indexOf("{{") < 0) { exact[key] = IT[key]; return; }
    var names = [];
    var source = key.split(/\{\{(\w+)\}\}/).map(function (part, index) {
      if (index % 2) { names.push(part); return "(.+?)"; }
      return part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    }).join("");
    patterns.push({ re: new RegExp("^" + source + "$"), names: names, out: IT[key], fixed: key.replace(/\{\{\w+\}\}/g, "").length , label: LABELS.indexOf(key) >= 0 });
  });
  // The most specific pattern first: "Select {{modelName}} model" before "Select {{name}}".
  patterns.sort(function (a, b) { return b.fixed - a.fixed; });

  function italian() {
    try { return /^it/i.test(localStorage.getItem("locale") || document.documentElement.lang || ""); } catch (e) { return false; }
  }

  // `visible` is true for text shown on the page: the label-only sentences are not read into it.
  function say(value, visible) {
    if (typeof value !== "string") return null;
    var trimmed = value.trim();
    if (!trimmed) return null;
    var done = exact[trimmed];
    if (done === undefined) {
      for (var i = 0; i < patterns.length && done === undefined; i++) {
        if (visible === true && patterns[i].label) continue;
        var match = patterns[i].re.exec(trimmed);
        if (!match) continue;
        done = patterns[i].out;
        patterns[i].names.forEach(function (name, at) { done = done.split("{{" + name + "}}").join(match[at + 1]); });
      }
    }
    return done === undefined ? null : value.replace(trimmed, done);
  }

  var ATTRIBUTES = ["title", "aria-label", "placeholder"];
  // Only Open WebUI's own words are translated, never what the person or Arc wrote: with the chat in
  // Italian «Delete the build folder» typed in the composer became «Elimina the build folder» under
  // the caret, and that was sent; the same line in an answer was shown translated (audit 2026-11-29).
  // Nothing inside these is touched, text or attribute (Open WebUI 0.11.4): the composer and any
  // field being typed in, a message's text (.markdown-prose in UserMessage and ContentRenderer, the
  // plain div when Markdown is off), code and command output, Earendel's diff cards, a session's
  // title in the sidebar. The holder's own title, aria-label and placeholder are chrome and stay
  // translated, as do a message's buttons, which sit outside its text.
  var CONTENT = '#chat-input, [contenteditable]:not([contenteditable="false"]), textarea, input, .markdown-prose, ' +
    '[id^="message-"] div.whitespace-pre-wrap, pre, code, .earendel-diff, #sidebar-chat-item';
  function written(node) {
    var parent = node.parentElement || node.parentNode;
    return !!(parent && typeof parent.closest === "function" && parent.closest(CONTENT));
  }
  // `known` is true only from the walk below, which has already looked above the node; an observer
  // hands over the node alone (and forEach an index), so the ancestors are checked here.
  function translate(node, known) {
    if (!node || (node.nodeType !== 1 && node.nodeType !== 3)) return;
    if (known !== true && written(node)) return;
    if (node.nodeType === 3) {
      var text = say(node.nodeValue, true);
      if (text !== null) node.nodeValue = text;
      return;
    }
    ATTRIBUTES.forEach(function (name) {
      var value = node.getAttribute(name);
      var next = value === null ? null : say(value);
      if (next !== null) node.setAttribute(name, next);
    });
    if (typeof node.matches === "function" && node.matches(CONTENT)) return;
    for (var child = node.firstChild; child; child = child.nextSibling) translate(child, true);
  }

  function start() {
    if (!italian() || !document.body) return;
    translate(document.body);
    new MutationObserver(function (changes) {
      changes.forEach(function (change) {
        if (change.type === "characterData" || change.type === "attributes") translate(change.target);
        else change.addedNodes.forEach(translate);
      });
    }).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ATTRIBUTES });
  }

  window.__earendelItalian = { say: say, translate: translate, keys: Object.keys(IT) };
  if (document.readyState !== "loading") start();
  else document.addEventListener("DOMContentLoaded", start);
})();

// The model selector, t3code-inspired (output/t3code-design/proposta.md, approved 2026-11-23). Open WebUI
// 0.11.4's own menu stays (Selector.svelte: its search, arrows, Enter and the virtual list are untouched);
// around it: a rail of providers that fills its search (Fuse searches id, tags and name; the host tags
// each cloud model with its provider, provider_icons.rs), ⌘1…⌘9 beside the first nine models while the
// menu is open (they type the model's id and press Enter, the menu's own path), and a last line with the
// cloud's spend today. The icons are the models' own images (official logos or monograms, the cloud mark on the
// ones whose messages leave the Mac); Open WebUI draws them round, the rail and the rows keep them square.
(function () {
  if (typeof window === "undefined" || typeof window.addEventListener !== "function" || typeof document === "undefined" ||
      typeof MutationObserver === "undefined") return;
  var t = window.__earendelText || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var MARK = "data-earendel-picker";
  var models = [];
  var budget = null;
  var progress = {};
  var loadedAt = 0;

  function token() { try { return localStorage.getItem("token") || ""; } catch (e) { return ""; } }
  function family(id) {
    var m = /^cloud\/([^\/]+)\//.exec(id || "");
    return m ? m[1] : "arc";
  }
  var LABELS = { arc: "Sul Mac", anthropic: "Anthropic", openai: "OpenAI", chatgpt: "ChatGPT", xai: "xAI" };
  function label(f) { return LABELS[f] || "Endpoint"; }
  function image(id) { return "/api/v1/models/model/profile/image?id=" + encodeURIComponent(id); }

  // The chat's models in the selector's order (its list comes from the same /api/models), and the budget.
  function load(done) {
    if (Date.now() - loadedAt < 15000) return done();
    loadedAt = Date.now();
    var headers = { Authorization: "Bearer " + token() };
    fetch("/api/models", { headers: headers, credentials: "same-origin" }).then(function (r) { return r.ok ? r.json() : { data: [] }; }).then(function (body) {
      models = (body.data || []).filter(function (m) { return m && m.id && !(m.info && m.info.meta && m.info.meta.hidden); }).map(function (m) { return m.id; });
      return fetch("/earendel/cloud", { headers: headers, credentials: "same-origin" });
    }).then(function (r) { return r && r.ok ? r.json() : null; }).then(function (cloud) {
      budget = cloud && cloud.enabled ? { spent: Number((cloud.today || {}).spent_usd || 0), limit: Number(cloud.daily_budget_usd || 0) } : null;
      done();
    }).catch(function () { done(); });
  }

  function dollars(n) { return n.toFixed(2).replace(".", ",") + " $"; }

  // Svelte's bind:value listens for input: set the value as a person's typing would.
  function search(input, text) {
    var setter = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input), "value");
    if (setter && setter.set) setter.set.call(input, text); else input.value = text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.focus();
  }

  // The row of exactly this model, once the menu's filter has drawn it, is clicked; Enter would
  // take whatever row the menu has highlighted. If it never appears (about 0.5 s), nothing is
  // picked and the search stays for the person to see.
  function choose(box, id, tries, trusted) {
    if (!document.body.contains(box)) return;
    var rows = box.querySelectorAll("button[role=option][data-value]");
    for (var i = 0; i < rows.length; i++) {
      if (rows[i].getAttribute("data-value") === id) {
        if (trusted && window.__earendelWebCloudSelected && box.querySelector(".earendel-project-scope")) window.__earendelWebCloudSelected(id);
        rows[i].click();
        return;
      }
    }
    if (tries > 0) setTimeout(function () { choose(box, id, tries - 1, trusted); }, 30);
  }

  function style() {
    if (document.getElementById("earendel-picker-style")) return;
    var s = document.createElement("style");
    s.id = "earendel-picker-style";
    s.textContent =
      "[" + MARK + "]{position:relative;padding-left:44px!important;min-width:22rem}" +
      ".earendel-rail{position:absolute;left:0;top:0;bottom:0;width:40px;display:flex;flex-direction:column;align-items:center;gap:4px;padding:6px 0;border-right:1px solid rgba(128,128,128,.18)}" +
      ".earendel-rail button{width:28px;height:28px;border-radius:7px;display:flex;align-items:center;justify-content:center;opacity:.75}" +
      ".earendel-rail button:hover,.earendel-rail button[aria-pressed=true]{opacity:1;background:rgba(128,128,128,.16)}" +
      ".earendel-rail img{width:18px;height:18px;border-radius:5px}" +
      ".earendel-rail .all{font-size:13px;line-height:1}" +
      "[" + MARK + "] button[role=option] img{border-radius:4px!important}" +
      ".earendel-jump{margin-left:6px;font-size:10.5px;line-height:1;padding:2px 4px;border-radius:4px;border:1px solid rgba(128,128,128,.3);opacity:.7;white-space:nowrap;flex:none;align-self:center}" +
      // An Arc row: the level, then the model on a smaller, dimmer line, both inside the row's 32 px
      // (the menu's virtual list counts rows of 32 px); the name's tooltip target may shrink.
      "[" + MARK + "] button[role=option] .min-w-0>div{min-width:0}" +
      "[data-earendel-arc] .min-w-0 .line-clamp-1{display:none}" +
      ".earendel-arc-name{display:flex;flex-direction:column;min-width:0}" +
      ".earendel-arc-name>span{display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;line-height:15px}" +
      ".earendel-arc-name>span+span{font-size:11px;line-height:13px;opacity:.6}" +
      ".earendel-foot{display:flex;align-items:center;gap:8px;padding:6px 8px 4px;font-size:11px;opacity:.75}" +
      ".earendel-foot i{display:block;width:70px;height:4px;border-radius:2px;background:rgba(128,128,128,.25);overflow:hidden}" +
      ".earendel-foot i b{display:block;height:100%;background:currentColor}";
    document.head.appendChild(s);
  }

  function rail(box, input) {
    var bar = document.createElement("div");
    bar.className = "earendel-rail";
    bar.setAttribute("role", "toolbar");
    bar.setAttribute("aria-label", t("Fornitori"));
    var all = document.createElement("button");
    all.type = "button";
    all.className = "all";
    all.textContent = "∗";
    all.setAttribute("data-term", "");
    all.setAttribute("aria-label", t("Tutti i modelli"));
    all.title = t("Tutti i modelli");
    bar.appendChild(all);
    var seen = {};
    models.forEach(function (id) {
      var f = family(id);
      if (seen[f]) return;
      seen[f] = true;
      var b = document.createElement("button");
      b.type = "button";
      b.setAttribute("data-term", f === "arc" ? "Sul Mac" : label(f));
      // The tooltip in the page's language; the search term stays the tag the host writes.
      var shown = f === "arc" ? t("Sul Mac") : label(f);
      b.setAttribute("aria-label", shown);
      b.title = shown;
      var img = document.createElement("img");
      img.src = image(id);
      img.alt = "";
      b.appendChild(img);
      bar.appendChild(b);
    });
    bar.addEventListener("mousedown", function (e) { e.preventDefault(); });
    bar.addEventListener("click", function (e) {
      var b = e.target.closest ? e.target.closest("button[data-term]") : null;
      if (!b) return;
      search(input, b.getAttribute("data-term"));
      paint(box, input);
    });
    box.appendChild(bar);
  }

  function foot(box) {
    var line = document.createElement("div");
    line.className = "earendel-foot";
    var text = "☁ " + t("= i messaggi escono dal Mac");
    if (budget && budget.limit > 0) {
      var share = Math.min(1, budget.spent / budget.limit);
      var name = document.createElement("span");
      name.textContent = t("Cloud oggi");
      var bar = document.createElement("i");
      var fill = document.createElement("b");
      fill.style.width = Math.round(share * 100) + "%";
      bar.appendChild(fill);
      var amount = document.createElement("span");
      amount.textContent = t("{{spent}} di {{limit}}", { spent: dollars(budget.spent), limit: dollars(budget.limit) }) + " · " + text;
      line.appendChild(name);
      line.appendChild(bar);
      line.appendChild(amount);
    } else {
      line.textContent = text;
    }
    box.appendChild(line);
  }

  // An Arc row's two lines (the level, the model it serves) beside the menu's own name, hidden by the
  // style; a row given another model loses them. Unchanged lines are not written again.
  function arc(row) {
    var names = window.__earendelArcNames;
    var id = row.getAttribute("data-value");
    var state = typeof progress[id] === "string" ? progress[id] : "";
    var parts = names && names.parts ? names.parts(id) : null;
    var lines = row.querySelector(".earendel-arc-name");
    var name = row.querySelector(".line-clamp-1");
    if ((!parts && !state) || !name || !name.parentNode) {
      if (lines) lines.remove();
      if (row.hasAttribute("data-earendel-arc")) row.removeAttribute("data-earendel-arc");
      return;
    }
    if (!lines) {
      lines = document.createElement("span");
      lines.className = "earendel-arc-name";
      lines.appendChild(document.createElement("span"));
      lines.appendChild(document.createElement("span"));
      name.parentNode.insertBefore(lines, name);
    }
    var level = parts ? parts.level : name.textContent;
    var heading = state ? level + " · " + state : level;
    var detail = parts ? parts.model : "";
    if (lines.children[0].textContent !== heading) lines.children[0].textContent = heading;
    if (lines.children[1].textContent !== detail) lines.children[1].textContent = detail;
    if (!row.hasAttribute("data-earendel-arc")) row.setAttribute("data-earendel-arc", "");
  }

  // The rail's pressed button follows the search; the first nine models show their key.
  function paint(box, input) {
    var term = (input.value || "").trim().toLowerCase();
    Array.prototype.forEach.call(box.querySelectorAll(".earendel-rail button"), function (b) {
      b.setAttribute("aria-pressed", (b.getAttribute("data-term") || "").toLowerCase() === term ? "true" : "false");
    });
    Array.prototype.forEach.call(box.querySelectorAll("button[role=option][data-value]"), function (row) {
      arc(row);
      var n = models.indexOf(row.getAttribute("data-value"));
      var hint = row.querySelector(".earendel-jump");
      if (n < 0 || n > 8) { if (hint) hint.remove(); return; }
      if (!hint) {
        hint = document.createElement("span");
        hint.className = "earendel-jump";
        var name = row.querySelector(".line-clamp-1");
        (name && name.parentNode ? name.parentNode : row).appendChild(hint);
      }
      var shortcut = "⌘" + (n + 1);
      if (hint.textContent !== shortcut) hint.textContent = shortcut;
    });
  }

  // An Open WebUI anchor that stopped matching (a new release renamed a class): said once in the
  // console with the control's name, and the control is shown in a fallback place (audit 2026-11-29).
  var warned = {};
  function missing(control, selector) {
    if (warned[control]) return;
    warned[control] = true;
    if (typeof console !== "undefined" && console.warn) console.warn("earendel: " + control + ": Open WebUI's " + selector + " not found; shown in a fallback place");
  }

  // The open menu: Open WebUI 0.11.4's Selector box ("z-40") around its search field; else the
  // nearest list or dialog around the field, else the field's grandparent.
  function current() {
    var input = document.getElementById("model-search-input");
    if (!input) return null;
    var box = input.closest ? input.closest("div.z-40") : null;
    if (!box) {
      ['[role="dialog"]', '[role="menu"]', '[role="listbox"]'].some(function (role) { box = input.closest ? input.closest(role) : null; return !!box; });
      var up = input.parentElement || input.parentNode;
      box = box || (up && (up.parentElement || up.parentNode)) || null;
      if (box) missing("Model menu rail", "div.z-40 (the model selector's box)");
    }
    return box ? { box: box, input: input } : null;
  }

  // Open WebUI clicks the option itself (including ⌘digit). Enter on the search
  // field selects its arrow-highlighted row without dispatching a click.
  function tellChoice(row, trusted) {
    var id = row && row.getAttribute("data-value");
    if (trusted && id && window.__earendelWebCloudSelected) window.__earendelWebCloudSelected(id);
    var bridge = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.earendelModelChoice;
    if (!id || family(id) !== "arc" || !bridge) return;
    if (row.getAttribute("aria-selected") !== "true") return bridge.postMessage({ model: id });
    // In a comparison a second click removes an already selected row. Let Svelte
    // update aria-selected before treating that click as a new choice.
    Promise.resolve().then(function () {
      if (!document.body.contains(row) || row.getAttribute("aria-selected") !== "false") bridge.postMessage({ model: id });
    });
  }

  function ensure() {
    var open = current();
    if (!open) return;
    style();
    if (!open.box.hasAttribute(MARK)) {
      open.box.setAttribute(MARK, "");
      var scope = document.createElement("p");
      scope.className = "earendel-project-scope";
      scope.style.cssText = "padding:.35rem .5rem;font-size:.75rem;line-height:1.35";
      scope.textContent = t("Nuovo progetto vuoto: con Invia autorizzi la richiesta e i file che il modello cloud produrrà solo per quel lavoro.");
      open.box.appendChild(scope);
      open.box.addEventListener("click", function (event) {
        var button = event.target.closest && event.target.closest("button");
        if (button && button.getAttribute("role") === "option") tellChoice(button, event.isTrusted);
      });
      open.input.addEventListener("keydown", function (event) {
        if (event.code === "Enter") tellChoice(open.box.querySelector('button[role=option][data-arrow-selected="true"]'), event.isTrusted);
      });
      load(function () {
        if (!document.body.contains(open.box) || open.box.querySelector(".earendel-rail")) return;
        rail(open.box, open.input);
        foot(open.box);
        paint(open.box, open.input);
      });
    }
    paint(open.box, open.input);
  }

  // ⌘1…⌘9 while the menu is open: the model is searched by its id and its own row is chosen.
  window.addEventListener("keydown", function (e) {
    if (!e.metaKey || e.altKey || e.ctrlKey || !/^[1-9]$/.test(e.key || "")) return;
    var open = current();
    if (!open) return;
    var id = models[Number(e.key) - 1];
    if (!id) return;
    e.preventDefault();
    e.stopPropagation();
    search(open.input, id);
    setTimeout(function () { choose(open.box, id, 16, e.isTrusted); }, 30);
  }, true);

  if (window.__earendelDom) window.__earendelDom.on(function () { ensure(); });
  else new MutationObserver(ensure).observe(document.documentElement, { childList: true, subtree: true });
  window.__earendelPicker = { ensure: ensure, downloads: function (labels) { progress = labels; ensure(); }, family: family, models: function () { return models; }, reload: function () { loadedAt = 0; } };
})();

// No model pulls through Ollama. Open WebUI 0.11.4's model selector offers «Scarica "…"» labelled
// «Ollama» for any search when GET /ollama/api/version answers (live final27o), and Earendel's engine
// answers it. Earendel never downloads through Ollama (it stays closed): the page gets no version,
// so the row is never drawn, and a pull never leaves the page.
(function () {
  var BLOCKED = /^\/ollama\/api\/(version|pull)$/;
  var original = window.fetch;
  window.fetch = function (input, init) {
    var url = typeof input === "string" ? input : (input && input.url) || "";
    var path = "";
    try { path = new URL(url, location.origin).pathname; } catch (e) { path = url; }
    if (BLOCKED.test(path)) {
      return Promise.resolve(new Response(JSON.stringify({ detail: "Earendel does not pull models through Ollama." }),
        { status: 404, headers: { "Content-Type": "application/json" } }));
    }
    return original.apply(this, arguments);
  };
})();

// Arc's three models by the model each uses now (founder, 2026-11-29: the menu said «Arc Heavy
// (qwen3.6:35b-coding)», the caller's name, while Inkling 2 Mini Q8_0 served it). The engine says what
// each level serves (GET /earendel/status → downloads: label, title, quant, also after «Usa per»): the
// chat's model list (/api/models) gets «Arc Heavy · Inkling 2 Mini Q8_0» as each Arc model's name, so the
// menu, the composer and the line under an answer say it; Open WebUI's tooltips that add the id
// («name (id)», the id alone on the icon) lose it. The engine not answering: the names stay as stored.
// These labels say «Q8» for the engine's «Q8_0» (too long for the menu, 2026-11-29); the tooltips keep
// the full value, and the menu's rows show the level and the model on two lines (the picker, parts()).
(function () {
  if (typeof window === "undefined" || typeof window.fetch !== "function" || typeof Response === "undefined") return;
  var original = window.fetch;
  var names = {};
  var full = {};
  var parts = {};
  var loadedAt = 0;
  function short(quant) { return String(quant || "").replace(/^(Q\d+)_0$/i, "$1"); }
  function token() { try { return localStorage.getItem("token") || ""; } catch (e) { return ""; } }
  var pending = null, version = 0, refreshNeeded = false;
  function apply(rows) {
    var found = {}, whole = {}, split = {};
    rows.forEach(function (m) {
      if (!m || !m.name || !m.label || !m.title || ["light", "medium", "heavy"].indexOf(m.role) < 0) return;
      var q = short(m.quant);
      found[m.name] = m.label + " · " + m.title + (q ? " " + q : "");
      whole[m.name] = m.label + " · " + m.title + (m.quant ? " " + m.quant : "");
      split[m.name] = { level: m.label, model: m.title + (q ? " · " + q : "") };
    });
    if (Object.keys(found).length) { names = found; full = whole; parts = split; }
  }
  function load() {
    if (Date.now() - loadedAt < 15000) return Promise.resolve(names);
    if (pending) return pending;
    var at = version;
    pending = Promise.resolve(original.call(window, "/earendel/status", { headers: { Authorization: "Bearer " + token() }, credentials: "same-origin", signal: AbortSignal.timeout(3000) }))
      .then(function (r) { return r && r.ok ? r.json() : null; })
      .then(function (status) {
        if (at === version && status && status.downloads) apply(status.downloads.models || []);
      }).catch(function () {}).then(function () { loadedAt = Date.now(); pending = null; return names; });
    return pending;
  }
  // Open WebUI 0.11.4 refreshes its shared model store when the pointer enters this child.
  // Refresh once after a role change, including when a new chat mounts its selector later.
  function refreshSelector() {
    if (!refreshNeeded || typeof document === "undefined") return;
    var button = document.querySelector('button[id^="model-selector-"][id$="-button"]');
    if (!button || !button.firstElementChild) return;
    refreshNeeded = false;
    button.firstElementChild.dispatchEvent(new MouseEvent("mouseenter"));
  }
  function update(rows) {
    version++;
    apply(rows);
    loadedAt = Date.now();
    refreshNeeded = true;
    refreshSelector();
    if (window.__earendelPicker) window.__earendelPicker.ensure();
  }
  window.fetch = function (input, init) {
    var url = typeof input === "string" ? input : (input && input.url) || "";
    var path = "";
    try { path = new URL(url, location.origin).pathname; } catch (e) { path = url; }
    var reply = original.apply(this, arguments);
    if (path !== "/api/models" || ((init && init.method) || "GET").toUpperCase() !== "GET") return reply;
    return Promise.all([reply, load()]).then(function (both) {
      var response = both[0];
      if (!response || !response.ok || !Object.keys(names).length || typeof response.clone !== "function") return response;
      return response.clone().json().then(function (body) {
        var changed = false;
        (body && body.data || []).forEach(function (m) {
          if (m && names[m.id] && m.name !== names[m.id]) { m.name = names[m.id]; changed = true; }
        });
        return changed ? new Response(JSON.stringify(body), { status: response.status, headers: { "Content-Type": "application/json" } }) : response;
      }).catch(function () { return response; });
    });
  };
  function tooltip(text) {
    var ids = Object.keys(names);
    for (var i = 0; i < ids.length; i++) {
      var id = ids[i];
      if (text === id || (text === names[id] && full[id] !== text)) return full[id];
      var tail = " (" + id + ")";
      if (text.length > tail.length && text.slice(-tail.length) === tail) {
        var rest = text.slice(0, -tail.length);
        return rest === names[id] ? full[id] : rest;
      }
    }
    return null;
  }
  function rewriteAll(found) {
    for (var i = 0; i < found.length; i++) {
      var box = found[i];
      if (box.children && box.children.length) continue;
      var text = String(box.textContent || "").trim();
      var words = tooltip(text);
      if (words !== null && words !== text) box.textContent = words;
    }
  }
  if (window.__earendelDom) {
    var dom = window.__earendelDom;
    dom.on(function (nodes) { refreshSelector(); if (nodes.length) rewriteAll(dom.within(nodes, ".tippy-content, .tippy-content *")); });
  } else if (typeof MutationObserver === "function" && typeof document !== "undefined" && document.documentElement) {
    new MutationObserver(function () { refreshSelector(); rewriteAll(document.querySelectorAll(".tippy-content, .tippy-content *")); })
      .observe(document.documentElement, {childList: true, subtree: true});
  }
  window.__earendelArcNames = { update: update, load: load, tooltip: tooltip, names: function () { return names; },
    parts: function (id) { return parts[id] || null; } };
})();

// Chat header (chat.css makes it solid): a hairline once the messages scroll under it.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  function update() {
    var nav = document.querySelector ? document.querySelector("nav.sticky.top-0.z-30") : null;
    if (!nav) return;
    var list = document.getElementById("messages-container");
    nav.classList.toggle("earendel-scrolled", !!list && list.scrollTop > 0);
  }
  window.__earendelHeader = update;
  document.addEventListener("scroll", update, true);
  setInterval(update, 1000);
})();

// First message of a new session: the elapsed time from the send (final6 retest). The page reaches
// Open WebUI through Arc's host, which chooses the route before passing the request on; Open WebUI
// creates the chat only after that, so for a new session's first message the host has no chat to
// post its status line to (11.5 s with a cold model). The page draws the same routing line in the
// answer's box from the send, until the chat exists and the host's line, counting from the same
// moment, takes over. Messages in an existing chat are left to the host.
// It sits where Open WebUI 0.11 draws the host's line (final7: it was left of Arc's logo): in the
// answer's text column, under the name, as the first child of ".chat-assistant > div", in the same
// type as StatusItem.svelte, so the handover does not move it.
// It goes only on evidence, never on a clock (audit 2026-11-29: it went 2.5 s after the chat's id
// appeared although the host had posted nothing, and it counted on over an error the host wrote into
// a 200 answer): the request failed; the host's line is drawn; the answer's content
// (ResponseMessage.svelte #response-content-container) has text, which is also where Error.svelte
// shows an error the host recorded; or the answer is finished with nothing in it (no text and no
// streaming cursor, the "animate-pulse" span shown while the message is not done).
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var ROUTING = t("Arc legge la richiesta e sceglie cosa fare.");  // handle.rs, phase "instradamento"
  var pending = {};

  function clock(ms) {
    var seconds = Math.max(0, Math.floor(ms / 1000));
    return Math.floor(seconds / 60) + ":" + ("0" + (seconds % 60)).slice(-2);
  }

  var nativeTurn = null;
  function notifyTurn(event) {
    var handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.earendelTurn;
    if (handler) handler.postMessage(event);
  }
  function finishTurn(id) {
    if (!nativeTurn || nativeTurn.id !== id) return;
    notifyTurn({id: id, done: true});
    nativeTurn = null;
  }
  function sentTurn(input, init) {
    var url = typeof input === "string" ? input : (input && input.url) || "";
    if (!/\/api\/chat\/completions(?:$|\?)/.test(url) || !init || typeof init.body !== "string") return null;
    try {
      var body = JSON.parse(init.body);
      if (!body || !body.id) return null;
      var messages = (body.messages || []).filter(function (m) { return m.role !== "system"; });
      var first = messages.length === 1 && messages[0].role === "user" && messages[0].content;
      if (!messages.length && body.user_message) first = body.user_message.content;
      if (Array.isArray(first)) first = first.filter(function (part) { return part.type === "text"; }).map(function (part) { return part.text; }).join(" ");
      var chat = body.chat_id && !String(body.chat_id).startsWith("local:") ? body.chat_id : "";
      var firstSend = !body.chat_id && body.parent_id === null && !!(body.user_message && body.user_message.id);
      return {id: String(body.id), chat: chat, firstSend: firstSend, title: typeof first === "string" ? first.trim().split(/\n/)[0].slice(0, 80) : "", line: firstSend ? t("Decido come gestire la richiesta…") : ROUTING};
    } catch (e) { return null; }
  }

  // The host can save the draft while another conversation is on screen.
  // Its message ID identifies the originating tab, even after the visible turn has changed.
  window.__earendelSavedTurn = function (id, chat) {
    if (typeof chat !== "string" || !/^[a-zA-Z0-9-]{1,64}$/.test(chat)) return;
    if (nativeTurn && nativeTurn.id === id) nativeTurn.chat = chat;
    notifyTurn({id: id, savedChat: chat});
  };
  window.__earendelDraftChat = function () {
    return nativeTurn && nativeTurn.firstSend && nativeTurn.chat && document.getElementById("message-" + nativeTurn.id) ? nativeTurn.chat : "";
  };

  var polledTurn = "";
  window.__earendelNativeStack = function (chat, data, action) {
    if (!data) return;
    if (!data.active) {
      if (nativeTurn && nativeTurn.chat === chat && nativeTurn.id === polledTurn) finishTurn(polledTurn);
      return;
    }
    if (!data.message_id) return;
    if (nativeTurn && nativeTurn.id !== data.message_id && (!nativeTurn.chat || nativeTurn.chat === chat)) return;
    var line = action || data.step || t("Arc sta lavorando");
    polledTurn = data.message_id;
    if (pending[polledTurn]) pending[polledTurn].label = line;
    if (nativeTurn && nativeTurn.id === polledTurn && nativeTurn.chat === chat && nativeTurn.line === line) return;
    var same = nativeTurn && nativeTurn.id === polledTurn ? nativeTurn : null;
    nativeTurn = {chat: chat, id: polledTurn, line: line, title: same ? same.title : ""};
    if (same && same.firstSend) nativeTurn.firstSend = true;
    notifyTurn(nativeTurn);
  };

  var original = window.fetch;
  window.fetch = function (input, init) {
    var turn = sentTurn(input, init);
    if (turn) {
      nativeTurn = turn;
      notifyTurn(turn);
      if (!turn.chat) pending[turn.id] = { sent: Date.now(), label: turn.line, line: null };
    }
    var answer = original.apply(this, arguments);
    if (turn && answer && typeof answer.then === "function") {
      var failed = function () { drop(turn.id); finishTurn(turn.id); };
      answer.then(function (response) {
        if (response && response.ok === false) failed();
        else if (turn.firstSend && response && typeof response.clone === "function") {
          response.clone().json().then(function (body) { window.__earendelSavedTurn(turn.id, body.chat_id); }).catch(function () {});
        }
      }, failed);
    }
    return answer;
  };

  function drop(id) {
    var item = pending[id];
    if (!item) return;
    if (item.line) item.line.remove();
    delete pending[id];
  }

  // The answer has spoken for itself: text (an answer or Open WebUI's error box), or finished empty.
  function answered(box) {
    var content = box && typeof box.querySelector === "function" ? box.querySelector("#response-content-container") : null;
    if (!content) return false;
    if (String(content.textContent || "").trim()) return true;
    return !content.querySelector(".animate-pulse");
  }

  function tick() {
    if (nativeTurn) {
      var shown = document.getElementById("message-" + nativeTurn.id);
      if (shown && shown.querySelector(".copy-response-button")) finishTurn(nativeTurn.id);
      else if (shown && !nativeTurn.firstSend && !nativeTurn.chat && location.pathname.startsWith("/c/")) {
        nativeTurn.chat = location.pathname.slice(3).split("/")[0];
        notifyTurn(nativeTurn);
      }
    }
    Object.keys(pending).forEach(function (id) {
      var item = pending[id];
      var now = Date.now();
      var box = document.getElementById("message-" + id);
      if (answered(box)) {
        drop(id);
        return;
      }
      var chat = box && box.getElementsByClassName("chat-assistant")[0];
      var slot = chat && chat.firstElementChild;
      if (!slot) return;
      if (slot.getElementsByClassName("status-description").length) {  // the host's line is there
        if (item.line) item.line.remove();
        delete pending[id];
        return;
      }
      if (!item.line || item.line.parentElement !== slot) {
        if (item.line) item.line.remove();
        item.line = document.createElement("div");
        item.line.setAttribute("data-earendel-first", "1");
        item.line.setAttribute("role", "status");
        item.line.className = "shimmer text-gray-500 dark:text-gray-500 line-clamp-1";
        item.line.style.cssText = "font-size:0.9375rem;padding:0.125rem 0";
        slot.insertBefore(item.line, slot.firstChild);
      }
      item.line.textContent = t("{{line}} · Tempo trascorso {{clock}}", {line: item.label, clock: clock(now - item.sent)});
    });
  }

  setInterval(tick, 500);
})();

// Status stack above the composer (design docs/design/journal-and-workspace-ui.md §3.3): only while
// this chat's turn runs, docked in the page flow (never floating), with the goal, the requirements
// ticked by the host's checks, and the current step. The host computes it all
// (/earendel/sessions/<chat>/stack); this only draws. A thin ridge folds it; the choice is per chat.
// Also: a long reasoning or step block scrolls inside itself (S4 defect 4).
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var FOLD = "earendel-stack-folded:";
  var box = null;
  var shown = "";
  var pending = false;

  function chatId() {
    var match = String(location.pathname || "").match(/^\/c\/([A-Za-z0-9-]{1,64})/);
    return match ? match[1] : (typeof window !== "undefined" && location.pathname === "/" && window.__earendelDraftChat ? window.__earendelDraftChat() : "");
  }
  function stored(key) {
    try { return localStorage.getItem(key); } catch (error) { return null; }
  }
  function folded(id) { return stored(FOLD + id) === "1"; }
  function advanced() { return stored("earendel-view-mode") === "advanced"; }

  function style() {
    if (!document.head && !document.documentElement) return;
    if (document.getElementById("earendel-stack-style")) return;
    var css = document.createElement("style");
    css.id = "earendel-stack-style";
    css.textContent = [
      "[id^='message-'] button[aria-expanded='true'] + div{max-height:min(45vh,32rem);overflow-y:auto;overscroll-behavior:contain}",
      "#earendel-stack{--fg:#1d1d1f;--muted:rgba(60,60,67,.62);--line:rgba(0,0,0,.09);--surface:rgba(246,246,248,.92);--ok:#248a3d;--bad:#d70015;--accent:#1f5f7a;",
      "margin:0 6px;border:1px solid var(--line);border-radius:14px;background:var(--surface);color:var(--fg);font:14px/1.4 system-ui,sans-serif;overflow:hidden}",
      "html.dark #earendel-stack{--fg:#f2f2f7;--muted:rgba(235,235,245,.6);--line:rgba(255,255,255,.1);--surface:rgba(28,28,30,.92);--ok:#30d158;--bad:#ff453a;--accent:#c7e6f3}",
      "#earendel-stack .ridge{display:block;width:100%;height:12px;border:0;padding:0;background:transparent;cursor:pointer}",
      "#earendel-stack .ridge::after{content:'';display:block;width:36px;height:3px;margin:4px auto 0;border-radius:2px;background:var(--line)}",
      "#earendel-stack .section{padding:2px 14px 8px}",
      "#earendel-stack .label{font:600 11px/1.6 system-ui,sans-serif;letter-spacing:.12em;color:var(--muted)}",
      "#earendel-stack .goal{font-weight:500}",
      "#earendel-stack ul{list-style:none;margin:2px 0 0;padding:0;max-height:24vh;overflow-y:auto}",
      "#earendel-stack li{display:flex;gap:8px;align-items:flex-start;padding:2px 0}",
      "#earendel-stack li svg{flex:none;margin-top:3px}",
      "#earendel-stack .now{display:flex;gap:8px;align-items:baseline}",
      "#earendel-stack .agents{margin-left:auto;color:var(--accent);font-weight:500;text-decoration:none;white-space:nowrap}",
      "#earendel-stack .agents:hover,#earendel-stack .agents:focus-visible{text-decoration:underline}",
      "#earendel-stack .detail{color:var(--muted);font-size:13px}",
    ].join("\n");
    var parent = document.head || document.documentElement;
    if (parent) parent.appendChild(css);
  }

  // Marks drawn as shapes, not characters: pending ring, ok tick, failed cross, plain bullet.
  function mark(state) {
    var ns = "http://www.w3.org/2000/svg";
    var svg = document.createElementNS(ns, "svg");
    svg.setAttribute("width", "12");
    svg.setAttribute("height", "12");
    svg.setAttribute("viewBox", "0 0 12 12");
    svg.setAttribute("aria-hidden", "true");
    function add(tag, attributes) {
      var shape = document.createElementNS(ns, tag);
      Object.keys(attributes).forEach(function (key) { shape.setAttribute(key, attributes[key]); });
      svg.appendChild(shape);
    }
    if (state === "ok") {
      add("circle", { cx: 6, cy: 6, r: 6, fill: "var(--ok)" });
      add("path", { d: "M3.2 6.2l1.9 1.9 3.7-4", stroke: "#fff", "stroke-width": 1.6, fill: "none", "stroke-linecap": "round" });
    } else if (state === "failed") {
      add("circle", { cx: 6, cy: 6, r: 6, fill: "var(--bad)" });
      add("path", { d: "M4 4l4 4M8 4l-4 4", stroke: "#fff", "stroke-width": 1.6, "stroke-linecap": "round" });
    } else if (state === "none") {
      add("circle", { cx: 6, cy: 6, r: 2, fill: "var(--muted)" });
    } else {
      add("circle", { cx: 6, cy: 6, r: 5, stroke: "var(--muted)", "stroke-width": 1.4, fill: "none" });
    }
    return svg;
  }

  function element(tag, className, text) {
    var node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  // A link the window answers (EarendelWindow: /earendel/open-agents, only on a link activation).
  // Open WebUI's SvelteKit router takes every same-site link with no target (client.js: it calls
  // preventDefault and routes it itself; with no route it falls back to location.href, which the
  // window sees as `.other`): the job line opened nothing (live 2026-11-30, de314b63). A target other
  // than _self is left to the browser, as Open WebUI's own Markdown links are (target="_blank").
  function leaveToWindow(link) {
    link.target = "_blank";
    link.rel = "noopener";
  }

  var WORDS = { ok: t("verificato"), failed: t("non verificato"), pending: t("da verificare"), none: "" };

  // The live line's words and clock, one for the answer's live line and the line above the composer
  // (founder, 2026-11-30: «Thinking… · 3 s», «Running npm test… · 4 min 37 s»). The host says what
  // happens now in the request's language (stack `step`, handle.rs now_text); the clock counts from the
  // request, anchored once per turn so it ticks every second between polls.
  function elapsed(ms) {
    var seconds = Math.max(0, Math.floor((Number(ms) || 0) / 1000));
    if (seconds < 60) return seconds + " s";
    var minutes = Math.floor(seconds / 60);
    if (minutes < 60) return minutes + " min " + (seconds % 60) + " s";
    return Math.floor(minutes / 60) + " h " + ("0" + (minutes % 60)).slice(-2) + " min";
  }
  function words(data) { return (data && typeof data.step === "string" && data.step.trim()) || t("Sto pensando…"); }
  function liveText(active, now) {
    return words(active && active.data) + " · " + elapsed((now || Date.now()) - ((active && active.since) || now || Date.now()));
  }
  if (typeof window !== "undefined") window.__earendelLive = {elapsed: elapsed, words: words, text: liveText};

  function build(id, data) {
    var root = element("div");
    root.id = "earendel-stack";
    root.setAttribute("role", "status");
    root.setAttribute("aria-label", t("Lavoro in corso"));
    // Native side panels: one status link; the journal and controls live beside the chat.
    if (panels()) {
      // The same words and clock as the answer's live line (native right panels section).
      var link = element("a", "earendel-job-line", liveText(current, Date.now()));
      link.href = "/earendel/open-agents?chat=" + encodeURIComponent(id);
      leaveToWindow(link);
      root.appendChild(link);
      return root;
    }
    var ridge = element("button", "ridge");
    ridge.type = "button";
    ridge.title = folded(id) ? t("Mostra il lavoro in corso") : t("Riduci");
    ridge.setAttribute("aria-label", ridge.title);
    ridge.addEventListener("click", function (event) {
      event.preventDefault();
      try { localStorage.setItem(FOLD + id, folded(id) ? "0" : "1"); } catch (error) { /* stays */ }
      shown = "";
      tick();
    });
    root.appendChild(ridge);
    var now = element("div", "section now");
    now.appendChild(element("span", "label", t("ADESSO")));
    now.appendChild(element("span", "", data.step || t("Arc sta lavorando")));
    if (folded(id)) {
      root.appendChild(now);
      return root;
    }
    if (data.goal) {
      var goal = element("div", "section");
      goal.appendChild(element("div", "label", t("OBIETTIVO")));
      goal.appendChild(element("div", "goal", data.goal));
      root.appendChild(goal);
    }
    var requirements = data.requirements || [];
    if (requirements.length) {
      var section = element("div", "section");
      section.appendChild(element("div", "label", t("REQUISITI")));
      var list = element("ul");
      requirements.forEach(function (row) {
        var item = element("li");
        item.appendChild(mark(row.state));
        var text = element("span", "", row.text || "");
        if (WORDS[row.state]) item.title = WORDS[row.state];
        item.setAttribute("aria-label", (row.text || "") + (WORDS[row.state] ? ", " + WORDS[row.state] : ""));
        item.appendChild(text);
        list.appendChild(item);
      });
      section.appendChild(list);
      root.appendChild(section);
    }
    // One line per call to a connected service: the host writes "Linear · get_issue · riuscito".
    var calls = data.connectors || [];
    if (calls.length) {
      var services = element("div", "section");
      services.appendChild(element("div", "label", t("SERVIZI COLLEGATI")));
      var callList = element("ul");
      calls.forEach(function (row) {
        var item = element("li");
        item.appendChild(mark(row.state === "pending" ? "pending" : row.state));
        item.setAttribute("aria-label", row.text || "");
        item.appendChild(element("span", "", row.text || ""));
        callList.appendChild(item);
      });
      services.appendChild(callList);
      root.appendChild(services);
    }
    // The native Agenti panel (EarendelWindow intercepts this path; nothing loads). Folded, the
    // stack stays one line.
    var agents = element("a", "agents", t("Agenti"));
    agents.href = "/earendel/open-agents";
    leaveToWindow(agents);
    agents.title = t("Arc e i suoi aiuti, con Ferma per ognuno");
    now.appendChild(agents);
    root.appendChild(now);
    if (advanced()) {
      var parts = [];
      if (data.detail) parts.push(data.detail);
      if (data.checks) parts.push(t("Verifiche: {{passed}} riuscite, {{failed}} fallite", {passed: data.checks.passed, failed: data.checks.failed}));
      if (parts.length) root.appendChild(element("div", "section detail", parts.join(" · ")));
    }
    return root;
  }

  function remove() {
    if (box) box.remove();
    box = null;
    shown = "";
    drawnFor = "";
  }

  // A failed or slow answer (Open WebUI busy, a dropped request) keeps the stack drawn for this chat;
  // only FAILURES answers in a row, or the host's own {active: false}, take it away.
  var FAILURES = 5;
  var failures = 0;
  var drawnFor = "";
  function failed(id) {
    failures += 1;
    if (drawnFor !== id || failures >= FAILURES) remove();
  }

  // This chat's running turn as the last poll said it: {chat, data, since, at}.
  var current = null;
  function panels() {
    return !!(document.documentElement && document.documentElement.getAttribute && document.documentElement.getAttribute("data-earendel-panels") === "right");
  }

  function render(id, data) {
    failures = 0;
    if (typeof window !== "undefined" && window.__earendelNativeStack && !(data && data.active && document.getElementById("message-" + data.message_id))) window.__earendelNativeStack(id, data);
    var composer = document.getElementById("message-input-container");
    if (!composer || !composer.parentElement || !data || !data.active) {
      current = null;
      if (typeof window !== "undefined") window.__earendelActiveStack = null;
      return remove();
    }
    drawnFor = id;
    if (panels()) {
      // The turn's start, kept while the polls agree with it (within 2 s), so the clock never jumps back.
      var now = Date.now();
      var since = now - (Number(data.elapsed_ms) || 0);
      if (current && current.chat === id && Math.abs(current.since - since) < 2000) since = current.since;
      current = {chat: id, data: data, since: since, at: now};
      if (typeof window !== "undefined") window.__earendelActiveStack = current;
    }
    var key = JSON.stringify([id, data, folded(id), advanced(), document.documentElement.getAttribute && document.documentElement.getAttribute("data-earendel-panels")]);
    if (key !== shown || !box || !box.isConnected) {
      var next = build(id, data);
      if (box && box.parentElement) box.replaceWith(next);
      box = next;
      shown = key;
    }
    if (box.nextElementSibling !== composer) composer.parentElement.insertBefore(box, composer);
  }

  function tick() {
    style();
    var id = chatId();
    if (!id) return remove();
    if (drawnFor && drawnFor !== id) remove();
    if (pending) return;
    pending = true;
    var token = stored("token") || "";
    // A status poll, not a model: an answer that has not come in 4 s is a failed one, so `pending`
    // never sticks.
    var abort = typeof AbortController === "function" ? new AbortController() : null;
    var timer = abort ? setTimeout(function () { abort.abort(); }, 4000) : null;
    var options = { headers: { Authorization: "Bearer " + token }, credentials: "same-origin" };
    if (abort) options.signal = abort.signal;
    Promise.resolve()
      .then(function () { return fetch("/earendel/sessions/" + id + "/stack", options); })
      .then(function (response) { return response && response.ok ? response.json() : Promise.reject(new Error("no stack")); })
      .then(function (data) { if (chatId() === id) render(id, data); }, function () { if (chatId() === id) failed(id); })
      .catch(function () { remove(); })
      .then(function () { if (timer) clearTimeout(timer); pending = false; });
  }

  setInterval(tick, 1000);
  if (document.readyState !== "loading") tick();
  else document.addEventListener("DOMContentLoaded", tick);
})();

// Avatars in the chat: Arc's, chosen in Impostazioni, beside its answers. The app sends it
// (window.__earendelAvatars, then the "earendel-avatars" event); Open WebUI's own image shows until
// then. Only the answers' model image is changed: the person's avatar is their Open WebUI profile
// image, which the app saves through Open WebUI's own route.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  if (typeof window === "undefined" || typeof document === "undefined" || typeof document.querySelectorAll !== "function" ||
      typeof window.addEventListener !== "function") return;
  var ARC = "img.assistant-message-profile-image";

  function paint() {
    var avatars = window.__earendelAvatars;
    var arc = avatars && typeof avatars.arc === "string" && avatars.arc.indexOf("data:image/png;base64,") === 0 ? avatars.arc : "";
    if (!arc) return;
    var images = document.querySelectorAll(ARC);
    for (var i = 0; i < images.length; i++) {
      if (images[i].getAttribute("src") !== arc) {
        images[i].setAttribute("src", arc);
        images[i].setAttribute("alt", "Arc");
      }
    }
  }

  window.__earendelPaintAvatars = paint;
  window.addEventListener("earendel-avatars", paint);
  // Once a frame through the page's watcher; the whole page, since Open WebUI may set an image's
  // src back without adding a node.
  if (window.__earendelDom) {
    window.__earendelDom.on(paint);
  } else if (typeof MutationObserver === "function" && document.documentElement) {
    var pending = false;
    new MutationObserver(function () {
      if (pending) return;
      pending = true;
      Promise.resolve().then(function () { pending = false; paint(); });
    }).observe(document.documentElement, {childList: true, subtree: true});
  }
  paint();
})();

// @ references in the composer: "@" then a few letters lists the chat's project files; picking one
// writes "@path" into the message as text. Nothing is attached: Arc reads the file in the project
// when it needs it. The app sends the list for the chat on screen (window.__earendelProjectFiles:
// {chat, project, files}); a chat without a project gets no list, and Open WebUI's own "@" menu
// is left as it is. While the list shows, the arrows, Invio, Tab and Esc are its own, and Open
// WebUI's menu is hidden.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  if (typeof window === "undefined" || typeof document === "undefined" || typeof document.addEventListener !== "function" ||
      typeof document.createElement !== "function") return;
  var LIMIT = 8;
  var menu = null;
  var state = null;  // {query, items, index}

  // "@" at the start or after a space, then the query up to the caret.
  function query(before) {
    var match = /(?:^|\s)@([^\s@]{0,120})$/.exec(String(before || ""));
    return match ? match[1] : null;
  }

  // Basename starts first, then path starts, then anywhere; at most LIMIT.
  function matches(files, text) {
    var needle = String(text || "").toLowerCase();
    var scored = [];
    (files || []).forEach(function (path) {
      if (typeof path !== "string" || !path) return;
      var lower = path.toLowerCase();
      var base = lower.slice(lower.lastIndexOf("/") + 1);
      var score = !needle ? 2 : base.indexOf(needle) === 0 ? 0 : lower.indexOf(needle) === 0 ? 1 : lower.indexOf(needle) >= 0 ? 2 : -1;
      if (score >= 0) scored.push([score, path]);
    });
    scored.sort(function (a, b) { return a[0] - b[0] || a[1].length - b[1].length || (a[1] < b[1] ? -1 : 1); });
    return scored.slice(0, LIMIT).map(function (pair) { return pair[1]; });
  }

  // A path with spaces is written in backticks, so it stays one reference.
  function insertion(path) {
    return "@" + (/\s/.test(path) ? "`" + path + "`" : path) + " ";
  }

  function chatOnScreen() {
    var match = /^\/c\/([A-Za-z0-9-]{1,64})/.exec(String((window.location && window.location.pathname) || ""));
    return match ? match[1] : "";
  }

  function projectFiles() {
    var data = window.__earendelProjectFiles;
    if (!data || data.chat !== chatOnScreen() || !Array.isArray(data.files)) return null;
    return data;
  }

  function composer(target) {
    return target && typeof target.closest === "function" ? target.closest("#chat-input") : null;
  }

  function textBeforeCaret(input) {
    if (input.tagName === "TEXTAREA") return input.value.slice(0, input.selectionStart);
    var selection = window.getSelection && window.getSelection();
    if (!selection || !selection.anchorNode || selection.anchorNode.nodeType !== 3) return "";
    return selection.anchorNode.data.slice(0, selection.anchorOffset);
  }

  function close() {
    state = null;
    if (menu && menu.parentElement) menu.parentElement.removeChild(menu);
    if (document.body && document.body.classList) document.body.classList.remove("earendel-at-open");
  }

  function draw(input, data) {
    var container = document.getElementById("message-input-container") || input.parentElement;
    if (!container) return close();
    if (!menu) {
      menu = document.createElement("div");
      menu.id = "earendel-at-menu";
      menu.setAttribute("role", "listbox");
      menu.setAttribute("aria-label", t("File del progetto"));
      menu.style.cssText = "position:absolute;left:12px;right:12px;bottom:100%;margin-bottom:6px;z-index:40;max-height:320px;" +
        "overflow:auto;padding:6px;border-radius:12px;background:var(--earendel-page,#fff);" +
        "border:1px solid rgba(127,127,127,.25);box-shadow:0 6px 24px rgba(0,0,0,.18);font-size:13px";
    }
    while (menu.firstChild) menu.removeChild(menu.firstChild);
    var title = document.createElement("div");
    title.textContent = t("File del progetto {{project}} · Invio per inserire, Esc per chiudere", {project: data.project});
    title.style.cssText = "padding:4px 8px 6px;opacity:.75;font-size:12px";
    menu.appendChild(title);
    if (!state.items.length) {
      var none = document.createElement("div");
      none.textContent = t("Nessun file corrisponde a “{{query}}”.", {query: state.query});
      none.style.cssText = "padding:6px 8px";
      menu.appendChild(none);
    }
    state.items.forEach(function (path, index) {
      var item = document.createElement("div");
      item.id = "earendel-at-" + index;
      item.setAttribute("role", "option");
      item.setAttribute("aria-selected", index === state.index ? "true" : "false");
      item.title = t("Riferimento al file, non allegato");
      item.textContent = path;
      item.style.cssText = "padding:6px 8px;border-radius:8px;cursor:pointer;font-family:ui-monospace,Menlo,monospace;" +
        (index === state.index ? "background:var(--earendel-accent,#1f5f7a);color:var(--earendel-on-fill,#fff)" : "");
      item.addEventListener("mousedown", function (event) {
        event.preventDefault();
        pick(input, index);
      });
      menu.appendChild(item);
    });
    menu.setAttribute("aria-activedescendant", state.items.length ? "earendel-at-" + state.index : "");
    if (menu.parentElement !== container) {
      if (container.style && !container.style.position) container.style.position = "relative";
      container.appendChild(menu);
    }
    if (document.body && document.body.classList) document.body.classList.add("earendel-at-open");
  }

  function update(input) {
    var data = projectFiles();
    var text = data && data.files.length ? query(textBeforeCaret(input)) : null;
    if (text === null) return close();
    state = {query: text, items: matches(data.files, text), index: 0};
    draw(input, data);
  }

  function pick(input, index) {
    if (!state || !state.items[index]) return close();
    var typed = state.query.length + 1;
    var text = insertion(state.items[index]);
    close();
    if (input.tagName === "TEXTAREA") {
      var end = input.selectionStart;
      input.setRangeText(text, end - typed, end, "end");
      input.dispatchEvent(new Event("input", {bubbles: true}));
      return;
    }
    var selection = window.getSelection();
    for (var i = 0; i < typed; i++) selection.modify("extend", "backward", "character");
    document.execCommand("insertText", false, text);
  }

  document.addEventListener("input", function (event) {
    var input = composer(event.target);
    if (input) update(input);
  }, true);

  // Capture phase: the list's keys never reach Open WebUI's editor while it shows.
  document.addEventListener("keydown", function (event) {
    if (!state) return;
    var input = composer(event.target);
    if (!input) return close();
    var key = event.key;
    if (key === "ArrowDown" || key === "ArrowUp") {
      if (state.items.length) state.index = (state.index + (key === "ArrowDown" ? 1 : state.items.length - 1)) % state.items.length;
      draw(input, projectFiles() || {project: ""});
    } else if ((key === "Enter" || key === "Tab") && state.items.length && !event.isComposing) {
      pick(input, state.index);
    } else if (key === "Escape") {
      close();
    } else {
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);

  document.addEventListener("focusout", function (event) {
    if (composer(event.target)) setTimeout(close, 150);
  }, true);

  // Open WebUI's own "@" menu (models, notes) stays out of the way while this list shows.
  var style = document.createElement("style");
  style.textContent = "body.earendel-at-open #suggestions-container{display:none!important}";
  if (document.head && typeof document.head.appendChild === "function") document.head.appendChild(style);

  window.__earendelAt = {query: query, matches: matches, insertion: insertion, close: close};
})();

// Diff cards: every file Arc changed, as a card in the answer. The host writes one ```diff block per
// file (developer_runtime/live.rs, files_block: a unified diff with "--- a/" and "+++ b/"); Open
// WebUI 0.11.4 draws it as a code block whose wrapper and code carry "language-diff". Here each one
// becomes a card: the file's icon and name, +N −M in green and red, a button that opens and closes
// it, removed lines on red, added on green, context neutral, old and new line numbers. A long diff
// shows its first lines and "Mostra tutto". The code block stays in the page, hidden, so Open
// WebUI's own re-rendering is untouched; without this script (the browser on 47322) the block is
// still a highlighted diff.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var COMPACT = 14;

  // A unified diff: the file's path, its counts and its lines with old and new numbers.
  function parseDiff(text) {
    var lines = String(text || "").replace(/^\s+(?=---)/, "").replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n");
    if (lines.length < 2 || lines[0].indexOf("--- ") !== 0 || lines[1].indexOf("+++ ") !== 0) return null;
    var strip = function (header) {
      var path = header.slice(4).split("\t")[0].trim();
      return path === "/dev/null" ? "" : path.replace(/^[ab]\//, "");
    };
    var path = strip(lines[1]) || strip(lines[0]) || "file";
    var rows = [], plus = 0, minus = 0, oldLine = 0, newLine = 0, hunks = 0;
    for (var i = 2; i < lines.length; i++) {
      var line = lines[i];
      var hunk = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)$/);
      if (hunk) {
        oldLine = Number(hunk[1]);
        newLine = Number(hunk[2]);
        hunks += 1;
        rows.push({kind: "hunk", text: line, old: "", new: ""});
      } else if (line.charAt(0) === "+") {
        plus += 1;
        rows.push({kind: "add", text: line.slice(1), old: "", new: newLine++});
      } else if (line.charAt(0) === "-") {
        minus += 1;
        rows.push({kind: "del", text: line.slice(1), old: oldLine++, new: ""});
      } else if (line.charAt(0) === "\\") {
        rows.push({kind: "note", text: line.slice(1).trim(), old: "", new: ""});
      } else {
        rows.push({kind: "ctx", text: line.slice(1), old: oldLine++, new: newLine++});
      }
    }
    if (!hunks) return null;
    var slash = path.lastIndexOf("/");
    return {path: path, name: path.slice(slash + 1), folder: slash > 0 ? path.slice(0, slash) : "", plus: plus, minus: minus, rows: rows};
  }

  function el(tag, className, text) {
    var item = document.createElement(tag);
    if (className) item.className = className;
    if (text !== undefined) item.textContent = String(text);
    return item;
  }

  // Draws the card into `card`, as nodes with text, never markup: a diff is the text of files Arc
  // wrote. `open`: the lines show; `full`: all of them, not only the first COMPACT.
  function fill(card, diff, open, full) {
    card.textContent = "";
    var head = el("button", "head");
    head.type = "button";
    head.setAttribute("aria-expanded", open ? "true" : "false");
    var counts = {path: diff.path, plus: diff.plus, minus: diff.minus};
    head.setAttribute("aria-label", open ? t("Chiudi {{path}}, {{plus}} righe aggiunte, {{minus}} tolte", counts)
      : t("Apri {{path}}, {{plus}} righe aggiunte, {{minus}} tolte", counts));
    head.appendChild(el("span", "icon"));
    head.appendChild(el("span", "name", diff.name));
    if (diff.folder) head.appendChild(el("span", "folder", diff.folder));
    head.appendChild(el("span", "plus", "+" + diff.plus));
    head.appendChild(el("span", "minus", "\u2212" + diff.minus));
    head.appendChild(el("span", "chevron", open ? "\u2303" : "\u2304"));
    card.appendChild(head);
    if (!open) return;
    var shown = full ? diff.rows : diff.rows.slice(0, COMPACT);
    var sign = {add: "+", del: "\u2212", ctx: "", hunk: "", note: ""};
    var lines = el("div", "lines");
    lines.setAttribute("role", "table");
    lines.setAttribute("aria-label", t("Righe cambiate in {{path}}", {path: diff.path}));
    shown.forEach(function (row) {
      var line = el("div", "line " + row.kind);
      line.appendChild(el("span", "num", row.old));
      line.appendChild(el("span", "num", row.new));
      line.appendChild(el("span", "sign", sign[row.kind]));
      line.appendChild(el("span", "code", row.text));
      lines.appendChild(line);
    });
    card.appendChild(lines);
    var more = diff.rows.length - shown.length;
    if (more > 0) {
      var button = el("button", "more", t("Mostra tutto ({{more}} righe in più)", {more: more}));
      button.type = "button";
      card.appendChild(button);
    }
  }

  function style() {
    if (document.getElementById("earendel-diff-style")) return;
    var parent = document.head || document.documentElement;
    if (!parent) return;
    var css = document.createElement("style");
    css.id = "earendel-diff-style";
    // Earendel's palette: Night, Paper, petrol and Ice; green and red at AA on their washes.
    css.textContent = [
      ".earendel-diff{--fg:#081321;--muted:#3f4f5c;--line:rgba(8,19,33,.10);--card:#ffffff;--head:#f2f5f7;--accent:#1f5f7a;--add:#166b2e;--del:#b3261e;--addbg:rgba(26,127,55,.10);--delbg:rgba(179,38,30,.10);--hunk:rgba(31,95,122,.08)}",
      "html.dark .earendel-diff{--fg:#f2f5f7;--muted:#b7cbd6;--line:rgba(199,230,243,.14);--card:#0f2236;--head:#0b1a2b;--accent:#c7e6f3;--add:#7fd49a;--del:#ff8a80;--addbg:rgba(127,212,154,.12);--delbg:rgba(255,138,128,.12);--hunk:rgba(199,230,243,.08)}",
      ".earendel-diff{margin:8px 0;border:1px solid var(--line);border-radius:12px;background:var(--card);color:var(--fg);overflow:hidden;font:13px/1.4 system-ui,sans-serif}",
      ".earendel-diff .head{display:flex;align-items:center;gap:8px;width:100%;padding:9px 12px;border:0;background:var(--head);color:inherit;font:inherit;text-align:left;cursor:pointer}",
      ".earendel-diff .icon{width:12px;height:14px;border:1.5px solid var(--accent);border-radius:2px;flex:none}",
      ".earendel-diff .name{font-weight:600}",
      ".earendel-diff .folder{color:var(--muted);font-size:12px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;min-width:0}",
      ".earendel-diff .plus{margin-left:auto;color:var(--add);font-weight:600;font-variant-numeric:tabular-nums}",
      ".earendel-diff .minus{color:var(--del);font-weight:600;font-variant-numeric:tabular-nums}",
      ".earendel-diff .chevron{color:var(--muted);width:14px;text-align:center}",
      ".earendel-diff .lines{border-top:1px solid var(--line);overflow-x:auto;font:12px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace}",
      ".earendel-diff .line{display:grid;grid-template-columns:3.2em 3.2em 1.4em max-content;min-width:100%}",
      ".earendel-diff .num{color:var(--muted);text-align:right;padding-right:8px;user-select:none;opacity:.8}",
      ".earendel-diff .sign{text-align:center;user-select:none}",
      ".earendel-diff .code{white-space:pre;padding-right:12px}",
      ".earendel-diff .add{background:var(--addbg)}.earendel-diff .add .sign{color:var(--add)}",
      ".earendel-diff .del{background:var(--delbg)}.earendel-diff .del .sign{color:var(--del)}",
      ".earendel-diff .hunk,.earendel-diff .note{background:var(--hunk);color:var(--muted)}",
      // Impostazioni › Aspetto › Diff dei file: "hidden" leaves only the "N file cambiati" card.
      "html[data-earendel-diffs=hidden] .earendel-diff{display:none!important}",
      ".earendel-diff .more{display:block;width:100%;padding:7px 12px;border:0;border-top:1px solid var(--line);background:transparent;color:var(--accent);font:inherit;cursor:pointer;text-align:left}",
    ].join("\n");
    parent.appendChild(css);
  }

  // The code block's own wrapper (Open WebUI's, with its Copy button): what the card stands in for.
  function blockOf(code) {
    var node = code;
    for (var depth = 0; node && node.parentElement && depth < 6; depth++) {
      if (node.querySelector && node.querySelector(".copy-code-button")) return node;
      node = node.parentElement;
    }
    return code;
  }

  // Aspetto's choice, set by the app on <html>: "open" (the default), "closed" or "hidden".
  function openByDefault() {
    var root = document.documentElement;
    return !(root && root.getAttribute && root.getAttribute("data-earendel-diffs") === "closed");
  }

  function draw(card) {
    fill(card, card.__diff, card.dataset.open === "true", card.dataset.full === "true");
  }

  function scan() {
    style();
    var codes = document.querySelectorAll("code.language-diff, pre.language-diff, div.language-diff");
    for (var i = 0; i < codes.length; i++) {
      var code = codes[i];
      if (code.querySelector && code.querySelector(".language-diff")) continue;  // the inner one carries the text
      var text = code.textContent || "";
      var diff = parseDiff(text);
      if (!diff) continue;
      var block = blockOf(code);
      var card = block.previousElementSibling;
      if (!card || !card.classList || !card.classList.contains("earendel-diff")) {
        card = document.createElement("div");
        card.className = "earendel-diff";
        card.dataset.open = openByDefault() ? "true" : "false";
        card.dataset.full = "false";
        block.parentElement.insertBefore(card, block);
      }
      if (card.dataset.source !== text) {
        card.dataset.source = text;
        card.__diff = diff;
        draw(card);
      }
      block.style.display = "none";
    }
  }

  document.addEventListener("click", function (event) {
    var target = event.target;
    var card = target && target.closest ? target.closest(".earendel-diff") : null;
    if (!card || !card.__diff) return;
    if (target.closest(".head")) {
      card.dataset.open = card.dataset.open === "true" ? "false" : "true";
      card.dataset.touched = "true";
    }
    else if (target.closest(".more")) card.dataset.full = "true";
    else return;
    event.preventDefault();
    draw(card);
  });
  // The choice changed in Impostazioni: cards the person has not opened or closed follow it.
  document.addEventListener("earendel-appearance", function () {
    var cards = document.querySelectorAll(".earendel-diff");
    for (var i = 0; i < cards.length; i++) {
      if (!cards[i].__diff || cards[i].dataset.touched === "true") continue;
      cards[i].dataset.open = openByDefault() ? "true" : "false";
      draw(cards[i]);
    }
  });
  setInterval(scan, 1000);
  window.__earendelDiff = {parseDiff: parseDiff, fill: fill, scan: scan, COMPACT: COMPACT};
})();

// Tool calls, Impostazioni › Aspetto › Chiamate degli strumenti. "Tecnica" (the default) is Open
// WebUI 0.11.4 as it is: a tool call opens on its input (name and value rows) and its output (a
// <pre> in .tool-call-body), in a bordered box. "Prodotto" keeps the call's line ("Ha usato …") and
// hides that box, so the chat reads as what Arc did, not how. The box has no stable name of its own:
// it is the "rounded-2xl p-2.5 space-y-2" that holds a .tool-call-body or the input rows, marked here
// once with .earendel-tool-detail; the app's attribute on <html> decides whether it shows.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  // Prodotto also names each tool in words (final26: "search_web", "fetch_url" stayed technical).
  // The call's line is Open WebUI's "Vedi risultato di {{NAME}}" / "Executing {{NAME}}..." (it-IT has
  // the first, not the second); in Prodotto it reads "Ha usato: Ricerca sul web" or "Sta usando: …".
  var NAMES = {
    search_web: t("Ricerca sul web"), web_search: t("Ricerca sul web"), fetch_url: t("Lettura di una pagina web"),
    fetch_page: t("Lettura di una pagina web"), read_url: t("Lettura di una pagina web"), get_webpage: t("Lettura di una pagina web"),
    write_file: t("Scrittura di un file"), create_file: t("Creazione di un file"), read_file: t("Lettura di un file"),
    delete_file: t("Eliminazione di un file"), list_files: t("Elenco dei file"), apply_edit: t("Modifica di un file"),
    run_command: t("Comando sul Mac"), run_check: t("Controllo del progetto"), start_project: t("Avvio di un progetto"),
    query_knowledge_files: t("Ricerca nei documenti"), query_knowledge_bases: t("Ricerca nei documenti"),
    search_knowledge_files: t("Ricerca nei documenti"), search_documents: t("Ricerca nei documenti"),
    search_chats: t("Ricerca nelle chat"), search_notes: t("Ricerca nelle note"),
    add_memory: t("Memoria"), search_memories: t("Memoria"), replace_memory_content: t("Memoria"), delete_memory: t("Memoria"),
    get_current_timestamp: t("Data e ora"), calculate_timestamp: t("Calcolo di una data"), delegate: t("Un sotto-agente"),
    update_plan: t("Piano di lavoro"), generate_image: t("Creazione di un'immagine"), execute_code: t("Esecuzione di codice"),
  };
  function human(name) {
    if (NAMES[name]) return NAMES[name];
    var words = String(name).replace(/[_-]+/g, " ").trim();
    return words ? words.charAt(0).toUpperCase() + words.slice(1) : name;
  }
  var LINE = /^(Vedi risultato di|View Result from|Executing|Esecuzione di|Preparing|Preparazione di)\s+([A-Za-z0-9_-]+)(\.\.\.|…)?$/;
  // Several calls fold under "Utilizzato" / "Utilizzando" (Explored / Exploring) with a summary
  // "5 search_web, 2 fetch_url" in the next text node (final26 G-119).
  var GROUP = /^(Utilizzato|Utilizzando|Explored|Exploring)$/;
  var TOOL = /^(?:(\d+) )?([A-Za-z0-9_-]+)$/;
  function summary(text) {
    var changed = false;
    var parts = String(text).split(", ").map(function (part) {
      var m = part.trim().match(TOOL);
      if (!m || !(NAMES[m[2]] || m[2].indexOf("_") >= 0)) return part;
      changed = true;
      return human(m[2]) + (m[1] ? " (" + m[1] + ")" : "");
    });
    return changed ? parts.join(", ") : null;
  }
  // The call's line, in words; `technical` puts Open WebUI's own text back.
  function rename(root, product) {
    var walker = document.createTreeWalker ? document.createTreeWalker(root, 4) : null;
    var node;
    var afterGroup = false;
    while (walker && (node = walker.nextNode())) {
      // Open WebUI's own text: the one kept, unless the page wrote the node again since (a count
      // that grows while the calls run).
      var ours = node.__earendelOriginal && node.nodeValue === node.__earendelShown;
      var original = ours ? node.__earendelOriginal : node.nodeValue;
      var trimmed = String(original).trim();
      if (!trimmed) continue;
      var grouped = afterGroup ? summary(trimmed) : null;
      afterGroup = GROUP.test(trimmed);
      var match = grouped ? null : trimmed.match(LINE);
      if (!grouped && !match) continue;
      var want = original;
      if (product && grouped) want = grouped;
      else if (product) want = !/^(Vedi|View)/.test(match[1]) ? t("Sta usando: {{tool}}…", {tool: human(match[2])}) : t("Ha usato: {{tool}}", {tool: human(match[2])});
      node.__earendelOriginal = product ? original : null;
      node.__earendelShown = product ? want : null;
      if (node.nodeValue !== want) node.nodeValue = want;
    }
  }


  function mark() {
    var product = document.documentElement && document.documentElement.getAttribute("data-earendel-tools") === "product";
    var messages = document.getElementById("messages-container");
    if (messages) rename(messages, product);
    var parts = document.querySelectorAll(".tool-call-body, .px-1.space-y-0\\.5 > .flex.gap-2.text-xs");
    for (var i = 0; i < parts.length; i++) {
      var box = parts[i].closest("div.rounded-2xl.space-y-2");
      if (box && !box.classList.contains("earendel-tool-detail")) box.classList.add("earendel-tool-detail");
    }
    if (!document.getElementById("earendel-tool-style") && (document.head || document.documentElement)) {
      var css = document.createElement("style");
      css.id = "earendel-tool-style";
      css.textContent = "html[data-earendel-tools=product] .earendel-tool-detail{display:none!important}";
      (document.head || document.documentElement).appendChild(css);
    }
  }
  document.addEventListener("earendel-appearance", mark);
  setInterval(mark, 1000);
  window.__earendelTools = {mark: mark, human: human, rename: rename, LINE: LINE};
})();

// Transcript view (founder request 14, 2026-11-28), as in Claude's desktop app: how much of a job's
// story the chat shows. Normale folds each step to one line and hides the reasoning (a block still
// thinking keeps its «Thinking…» line, so a slow model does not look stuck); Ragionamento also shows
// the reasoning, folded in place; Dettagliata opens the reasoning. Open WebUI groups consecutive
// reasoning and steps under one «Explored …» line (MarkdownTokens getDisplayTokens): that group and its
// steps, the blocks of a tool call, start closed at every level and open only on the person's click
// (founder, 2026-11-29). The default is Impostazioni › Aspetto's (the app's data-earendel-transcript-default
// on <html>); a chat chooses its own in the «…» menu of its header (kept in this page, per chat).
// Display only: nothing the host stores or sends changes.
// Open WebUI 0.11.4 puts a block's content in the page only while it is open (Collapsible.svelte,
// ToolCallDisplay.svelte), so the level opens and closes blocks with their own header, once per block
// and level: what the person opens or closes afterwards stays. Blocks (MarkdownTokens.svelte): a group
// of steps is [id$=-detail-group] (its header button has an aria-label), a step is [id$=-tc] (header
// div[role=button], its bordered box there only while open), the reasoning is a Collapsible: a
// button[aria-expanded] without aria-label straight inside its root. A step whose box would be empty
// (no input, no output) is marked once it is done and has nothing to open.
// A plain <details> (the host's «Command run», «Command failed…» and finished plan, or one a model
// writes in an answer) is the same Collapsible, with no mark of its kind on the page: only the header's
// words differ. Collapsible.svelte prints its own titles for the reasoning («Thought for…», «Thought»,
// «Thinking...», in Open WebUI's language: REASONING below has the English and the Italian ones, read
// from its it-IT file: «Pensiero per…», «Pensiero», «Sto pensando...») and
// the summary as written for anything else. Only a header with those words is the reasoning; every
// other block stays in sight at every level, folded, and opens in Dettagliata. A title this list does
// not know (another language) shows the reasoning folded in Normale: more than asked, never less.
(function () {
  if (typeof window !== "undefined" && window.__earendelTranscript) return;
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var KEY = "earendel-transcript:";
  var LEVELS = ["normal", "reasoning", "detailed"];
  var NAMES = {normal: t("Normale"), reasoning: t("Ragionamento"), detailed: t("Dettagliata")};
  var memory = {};
  var applied = {};
  var REASONING = /^(?:Reasoning|Thought(?: for .+)?|Thinking\.\.\.|Pensiero(?: per .+)?|Sto pensando\.\.\.)$/;
  // A tool call's block: MarkdownTokens draws it «…-tc», StructuredOutputRenderer (an answer with
  // `output` items) «…-tool-call» (live 2026-11-30: the latter escaped every rule and stayed open).
  var STEPS = "[id$='-tc'], [id$='-tool-call']";
  // A group of them: «…-detail-group» there, «…-detail-group-N» here.
  function isGroup(node) { return !!node && /-detail-group(?:-\d+)?$/.test(node.id || ""); }

  function chatId() {
    var match = String(location.pathname || "").match(/^\/c\/([A-Za-z0-9-]{1,64})/);
    return match ? match[1] : "";
  }
  function stored(key) {
    try { var value = localStorage.getItem(key); if (value !== null) return value; } catch (error) {}
    return key in memory ? memory[key] : null;
  }
  function keep(key, value) {
    memory[key] = value;
    try { localStorage.setItem(key, value); } catch (error) {}
  }
  function fallback() {
    var html = document.documentElement;
    var value = html && html.getAttribute ? html.getAttribute("data-earendel-transcript-default") : null;
    return LEVELS.indexOf(value) >= 0 ? value : "normal";
  }
  function level(id) {
    var value = id ? stored(KEY + id) : null;
    return LEVELS.indexOf(value) >= 0 ? value : fallback();
  }

  function style() {
    if (document.getElementById("earendel-transcript-style") || !(document.head || document.documentElement)) return;
    var css = document.createElement("style");
    css.id = "earendel-transcript-style";
    css.textContent = [
      "html:not([data-earendel-panels=right])[data-earendel-transcript=normal] .earendel-reasoning:not(:has(.shimmer)){display:none!important}",
      ":is([id$='-tc'],[id$='-tool-call']) .rounded-2xl.space-y-2:not(:has(*)){display:none!important}",
      ":is([id$='-tc'],[id$='-tool-call'])[data-earendel-empty] > [role=button]{pointer-events:none;cursor:default}",
      ":is([id$='-tc'],[id$='-tool-call'])[data-earendel-empty] > [role=button] > div > div:last-child{display:none!important}",
      "html[data-earendel-panels=right] #messages-container .chat-assistant :is([id$='-tc'],[id$='-tool-call'],.earendel-activity-block,.earendel-diff,.earendel-live-status){display:none!important}",
      "html[data-earendel-panels=right] #messages-container .chat-assistant [id*='-detail-group'] > div:first-child > [aria-expanded][aria-label]{display:none!important}",
      "html[data-earendel-panels=right] .chat-assistant .earendel-reasoning > button{display:none!important}",
      "html[data-earendel-panels=right] .chat-assistant .earendel-reasoning:not(.earendel-reasoning-open) > :not(button){display:none!important}",
      "html[data-earendel-panels=right] .chat-assistant:has(.earendel-live-line) :has(> .status-description){display:none!important}",
      // Open WebUI's streaming caret (ResponseMessage.svelte: a pulsing <span> alone in a row) stood on a
      // line of its own above the live line (live 2026-11-30): the live line says Arc is working.
      ".chat-assistant:has(.earendel-live-line) #response-content-container > div:has(> span.animate-pulse:only-child){display:none!important}",
      // An opened step group shows each command and its output as plain monospace text, never Open
      // WebUI's code box with Collapse, Save, Copy and line numbers (live 2026-11-30, A-it-light-3).
      "html[data-earendel-panels=right] .earendel-step-group .sticky:has(.copy-code-button),html[data-earendel-panels=right] .earendel-step-group .cm-gutters{display:none!important}",
      "html[data-earendel-panels=right] .earendel-step-group .rounded-2xl.border{border:0!important;border-radius:0!important;background:transparent!important;margin:2px 0!important}",
      "html[data-earendel-panels=right] .earendel-step-group :is(.cm-editor,.cm-scroller,.cm-content,.cm-activeLine,pre,.hljs,[class*=bg-white],[class*=bg-gray-50]){background:transparent!important}",
      "html[data-earendel-panels=right] .earendel-step-group [class*=pt-6]{padding-top:0!important}html[data-earendel-panels=right] .earendel-step-group [class*=-mt-8]{margin-top:0!important}",
      "html[data-earendel-panels=right] .earendel-step-group :is(.cm-content,pre,code){color:rgb(107 114 128)!important;font-size:12px!important}",
      ".earendel-chat-tools{color:rgb(107 114 128);font-size:.9375rem;margin:.125rem 0}.earendel-chat-tools summary{cursor:pointer;overflow-wrap:anywhere}.earendel-chat-tools pre{font:12px ui-monospace,monospace;white-space:pre-wrap;overflow-wrap:anywhere;margin:.35rem 0}",
      ".earendel-thought,.earendel-live-line{display:flex;align-items:center;gap:6px;max-width:100%;padding:2px 0;border:0;background:transparent;color:rgb(107 114 128);font:inherit;font-size:.9375rem;text-align:left;cursor:pointer}",
      ".earendel-thought .words,.earendel-live-line .words{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;min-width:0;color:inherit;text-decoration:none}",
      ".earendel-thought .chevron,.earendel-live-line .chevron{flex:none;opacity:.7}",
      ".earendel-thought[aria-expanded=true] .chevron{transform:rotate(90deg)}",
      ".earendel-live-line .clock{flex:none;font-variant-numeric:tabular-nums}",
      ".earendel-live-line .spinner{flex:none;width:10px;height:10px;border:1.5px solid currentColor;border-right-color:transparent;border-radius:50%;animation:earendel-spin .9s linear infinite}",
      "@keyframes earendel-spin{to{transform:rotate(360deg)}}",
      "html[data-earendel-panels=right] .earendel-job-line[hidden]{display:none!important}",
      "html[data-earendel-panels=right] .earendel-job-line{display:inline-block;padding:4px 8px;color:inherit;cursor:pointer}",
      "html[data-earendel-tools=product][data-earendel-transcript=detailed] .earendel-tool-detail{display:block!important}",
      ".earendel-transcript-label{padding:6px 8px 2px;font-size:11px;letter-spacing:.06em;opacity:.6}",
      ".earendel-transcript-item .tick{width:14px;flex:none}",
    ].join("\n");
    (document.head || document.documentElement).appendChild(css);
  }

  function header(root) {
    for (var i = 0; i < root.children.length; i++) {
      if (root.children[i].getAttribute("role") === "button") return root.children[i];
    }
    return null;
  }

  // A header's words, without its icons: the spinner of a block still running is an <svg> with a
  // <style> inside, whose text would otherwise count as part of the title.
  function words(node) {
    var kids = node.childNodes;
    if (!kids) return String(node.textContent || "");
    var text = "";
    for (var i = 0; i < kids.length; i++) {
      if (kids[i].nodeType === 3) text += kids[i].nodeValue;
      else if (kids[i].nodeType === 1 && !/^(svg|style)$/i.test(kids[i].tagName || "")) text += words(kids[i]);
    }
    return text;
  }

  function groupHead(group) {
    return group.querySelector("[role=button][aria-expanded][aria-label]") || group.querySelector("button[aria-expanded]");
  }

  function blocks(root) {
    var found = [];
    var groups = Array.prototype.filter.call(root.querySelectorAll("[id]"), isGroup);
    for (var i = 0; i < groups.length; i++) {
      var head = groupHead(groups[i]);
      if (head) found.push({key: groups[i].id, kind: "group", head: head, open: head.getAttribute("aria-expanded") === "true"});
    }
    var steps = root.querySelectorAll(STEPS);
    for (var j = 0; j < steps.length; j++) {
      var line = header(steps[j]);
      if (!line) continue;
      var box = steps[j].querySelector(".rounded-2xl.space-y-2");
      if (box && !box.firstElementChild && !line.querySelector(".shimmer")) steps[j].setAttribute("data-earendel-empty", "true");
      found.push({key: steps[j].id, kind: "step", head: line, open: !!box, empty: steps[j].getAttribute("data-earendel-empty") === "true"});
    }
    var counts = {};
    var buttons = root.querySelectorAll("button[aria-expanded]:not([aria-label])");
    for (var k = 0; k < buttons.length; k++) {
      var button = buttons[k];
      var holder = button.parentElement;
      var message = button.closest("[id^='message-']");
      if (!holder || holder.id || !message || button.closest(".earendel-diff, [id^='earendel']")) continue;
      var title = words(button).replace(/\s+/g, " ").trim();
      var thought = REASONING.test(title);
      var activity = /^(?:(?:Plan|Piano) · \d+|Command run$|Command failed,|Comando eseguito$|Comando non riuscito,|(?:What Arc did|Cosa ha fatto Arc)(?: · |$))/.test(title);
      holder.classList.toggle("earendel-activity-block", activity);
      holder.classList.toggle("earendel-reasoning", thought);
      // Any other plain block: the host's grey step lines while a job works (live.rs group_blocks).
      holder.classList.toggle("earendel-step-group", !thought && !activity);
      // One count for both kinds, so a block keeps its key whatever its header says.
      counts[message.id] = (counts[message.id] || 0) + 1;
      found.push({key: message.id + ":reasoning-" + counts[message.id], kind: thought ? "reasoning" : "details", head: button, holder: holder, title: title, open: button.getAttribute("aria-expanded") === "true"});
    }
    return found;
  }

  // The blocks of a tool call (a group of steps, a step with its input and output) start closed at
  // every level and open only when the person clicks them (founder, 2026-11-29: «Explored fetch_url,
  // write_file» and «View Result from fetch_url» drawn open filled the chat). Open WebUI draws them
  // again while the answer streams, sometimes open: each pass puts them back where the person left them,
  // or closed. `byPerson` holds what the person did, by block; `driving` marks the view's own clicks.
  var byPerson = {};
  var driving = false;
  function toolBlock(target) {
    var step = target.closest(STEPS);
    var line = step && header(step);
    if (line && line.contains(target)) return {id: step.id, open: !!step.querySelector(".rounded-2xl.space-y-2")};
    var group = target;
    while (group && !isGroup(group)) group = group.parentElement;
    var head = group && groupHead(group);
    if (head && head.contains(target)) return {id: group.id, open: head.getAttribute("aria-expanded") === "true"};
    return null;
  }
  // Capture: the header's own handler, which opens or closes the block, runs after this.
  document.addEventListener("click", function (event) {
    var target = event.target;
    if (driving || !target || typeof target.closest !== "function") return;
    var hit = toolBlock(target);
    if (hit) byPerson[api.chat() + "|" + hit.id] = !hit.open;
    // Any other block's header (a plain <details>: the host's grey step lines): the choice is kept on
    // its holder with the words it had, since Open WebUI keys blocks by position and reuses a holder
    // for another block (live 2026-11-30: a thought's slot became «Read leggi_dati.py», drawn open).
    var button = target.closest("button[aria-expanded]:not([aria-label])");
    var holder = button && button.parentElement;
    if (holder && !holder.id && !holder.classList.contains("earendel-reasoning") && button.closest("[id^='message-']")) {
      holder.__earendelPerson = {open: button.getAttribute("aria-expanded") !== "true", title: stem(words(button))};
    }
  }, true);
  // A block's kind in its words: «Ran 1 command» and «Ran 2 commands» are one group growing.
  function stem(title) { return String(title || "").replace(/\s+/g, " ").trim().split(/\d/)[0].trim(); }
  function click(head) {
    driving = true;
    try { head.click(); } finally { driving = false; }
  }

  // Each block once per level; a step with nothing inside is closed and stays so; a tool call's blocks
  // as the person left them, or closed.
  function apply(id) {
    id = id || api.chat();
    var chosen = level(id);
    var html = document.documentElement;
    if (html && html.getAttribute("data-earendel-transcript") !== chosen) html.setAttribute("data-earendel-transcript", chosen);
    style();
    var root = document.getElementById("messages-container");
    if (!root) return;
    var list = blocks(root);
    if (html.getAttribute("data-earendel-panels") === "right" && window.__earendelPanelTranscript) window.__earendelPanelTranscript.scan(root, id);
    for (var i = 0; i < list.length; i++) {
      var block = list[i];
      var key = id + "|" + block.key;
      // Native side panels (data-earendel-panels=right): the conversation stays quiet. Each reasoning
      // block is one closed line drawn by __earendelPanelTranscript (thought()), not the level; a group
      // is kept open only so the reasoning Open WebUI draws inside it exists in the page, while its header
      // and its steps are hidden (style()), the activity being in the right-hand panel.
      var quiet = html.getAttribute("data-earendel-panels") === "right";
      if (quiet && block.kind === "reasoning") continue;
      if (block.kind === "group" || block.kind === "step") {
        var keep = quiet && (block.kind === "group" || block.head.parentElement.__earendelToolName) ? true : key in byPerson ? byPerson[key] && !block.empty : false;
        if (block.open !== keep) click(block.head);
        continue;
      }
      // In the quiet conversation every other block (the host's grey step lines) is closed on every pass
      // unless the person opened it: Open WebUI draws a reused one open (founder, 2026-11-30).
      if (quiet && block.kind === "details") {
        var choice = block.holder && block.holder.__earendelPerson;
        var open = !!(choice && choice.open && choice.title === stem(block.title));
        if (block.open !== open) click(block.head);
        continue;
      }
      var want = !quiet && chosen === "detailed" && !block.empty;
      if (applied[key] === chosen && !(block.empty && block.open)) continue;
      applied[key] = chosen;
      if (block.open !== want) click(block.head);
    }
  }

  function choose(id, value) {
    if (!id || LEVELS.indexOf(value) < 0) return;
    keep(KEY + id, value);
    apply(id);
  }

  // The «…» menu of the chat's header (Navbar/Menu.svelte: #chat-context-menu-button opens a
  // DropdownMenu of 12.5rem): the three levels on top, in its own items' look.
  function menu() {
    var all = document.querySelectorAll(".app-dropdown-menu");
    for (var i = all.length - 1; i >= 0; i--) {
      if (String(all[i].className).indexOf("max-w-[12.5rem]") >= 0) return all[i];
    }
    return null;
  }
  // Its own trigger closes it (common/Dropdown.svelte toggles on a click); never an Escape, which
  // Open WebUI also reads as «cancel the recording» (VoiceRecording.svelte) and «close the dialog».
  function close() {
    var trigger = document.getElementById("chat-context-menu-button");
    if (trigger) trigger.click();
  }
  function mark(box, id) {
    var chosen = level(id);
    var items = box.querySelectorAll(".earendel-transcript-item");
    for (var i = 0; i < items.length; i++) {
      var on = items[i].getAttribute("data-level") === chosen;
      items[i].setAttribute("aria-checked", on ? "true" : "false");
      items[i].querySelector(".tick").textContent = on ? "✓" : "";
    }
  }
  function fill(box) {
    var id = api.chat();
    if (!id || !box) return;
    if (box.querySelector(".earendel-transcript-item")) return mark(box, id);
    var model = box.querySelector("button");
    var line = box.querySelector("hr");
    var first = box.firstChild;
    var label = document.createElement("div");
    label.className = "earendel-transcript-label";
    label.textContent = t("Vista della trascrizione");
    box.insertBefore(label, first);
    LEVELS.forEach(function (value) {
      var item = document.createElement("button");
      item.type = "button";
      item.className = (model ? model.className + " " : "") + "earendel-transcript-item";
      item.setAttribute("role", "menuitemradio");
      item.setAttribute("data-level", value);
      var tick = document.createElement("span");
      tick.className = "tick";
      var name = document.createElement("div");
      name.className = "flex items-center";
      name.textContent = NAMES[value];
      item.appendChild(tick);
      item.appendChild(name);
      item.addEventListener("click", function (event) {
        event.preventDefault();
        event.stopPropagation();
        choose(id, value);
        mark(box, id);
        close();
      });
      box.insertBefore(item, first);
    });
    var rule = document.createElement("hr");
    rule.className = line ? line.className : "";
    box.insertBefore(rule, first);
    mark(box, id);
  }
  // An Open WebUI anchor that stopped matching (a new release renamed a class): said once in the
  // console with the control's name, and the control is shown in a fallback place (audit 2026-11-29).
  var warned = {};
  function missing(control, selector) {
    if (warned[control]) return;
    warned[control] = true;
    if (typeof console !== "undefined" && console.warn) console.warn("earendel: " + control + ": Open WebUI's " + selector + " not found; shown in a fallback place");
  }
  // The menu that the «…» button opened when Open WebUI's 12.5rem DropdownMenu is not found: a menu
  // that was not on the page before the click, shown, and not one of Earendel's own (the Ragionamento
  // menu stays on <body>, hidden).
  function menus() {
    return Array.prototype.slice.call(document.querySelectorAll('.app-dropdown-menu, [role="menu"]'));
  }
  function anyMenu(before) {
    var fresh = menus().filter(function (m) {
      var own = String(m.id || "").indexOf("earendel") === 0 || (typeof m.closest === "function" && m.closest("[id^='earendel']"));
      var hidden = typeof m.hasAttribute === "function" && m.hasAttribute("hidden");
      return before.indexOf(m) < 0 && !own && !hidden;
    });
    return fresh.length ? fresh[fresh.length - 1] : null;
  }
  function wait(tries, before) {
    setTimeout(function () {
      var box = menu();
      if (box) return fill(box);
      if (tries > 0) return wait(tries - 1, before);
      // No new menu: the click closed it. A new menu that is not the one expected: Open WebUI changed.
      var other = anyMenu(before);
      if (!other) return;
      missing("Transcript view", ".app-dropdown-menu.max-w-[12.5rem] (the chat's «…» menu)");
      fill(other);
    }, 50);
  }
  document.addEventListener("click", function (event) {
    var target = event.target;
    if (target && target.closest && target.closest("#chat-context-menu-button")) wait(20, menus());
  }, true);

  document.addEventListener("earendel-appearance", function () { apply(); });
  // Hide native tool output before the first timed scan (including a history page restored open).
  if (document.head) style();
  setInterval(function () { apply(); }, 500);
  // `chat` is the page's chat; AppearanceCheck names one on its page, which has no /c/ address.
  var api = {apply: apply, choose: choose, level: level, fill: fill, chat: chatId, LEVELS: LEVELS, click: click};
  window.__earendelTranscript = api;
})();

// Native right panels: Open WebUI owns these nodes. Keep its message and disclosure handlers
// in place. Show reasoning, tool-call groups and the finished job’s activity in the answer.
(function () {
  if (typeof window === "undefined" || typeof document === "undefined") return;
  var t = window.__earendelText || function (text) { return text; };
  // The host's status line in the answer and the stack's step and detail are computed at different
  // moments, and carry clocks («Installing express… 2 min», «… 14 s ago», 1d2acbfe): they are compared
  // with every figure taken out, whole or by their first part («what happens now · …»).
  function bare(text) { return String(text || "").replace(/\d+(?:[.,]\d+)*/g, "#").replace(/\s+/g, " ").trim(); }
  function isStatus(text, data) {
    var line = bare(text);
    if (!line || !data) return false;
    var head = line.split(" · ")[0];
    return [data.step, data.detail].some(function (known) {
      var said = bare(known);
      return !!said && (said === line || said.split(" · ")[0] === head);
    });
  }
  // A live view ends with the host status in italics (developer_runtime/live.rs: «*line*», a <p> with
  // one <em>). Use only text that the current chat's stack identifies, so an italic paragraph in the
  // delivery stays. Done for every answer, before anything else: live on de314b63 a job still
  // generating had no tool block yet, scan() returned early and the line stayed in the chat. Open
  // WebUI keys paragraphs by position (MarkdownTokens.svelte, {#each … (tokenIdx)}), so a marked <p>
  // can later hold the delivery's text: the mark holds only while the text is the one marked.
  function liveStatus(answer, chat) {
    var active = window.__earendelActiveStack;
    var data = active && active.chat === chat ? active.data : null;
    // A marked <p> Open WebUI reused for the delivery may hold no lone <em> any more: unmark it first.
    answer.querySelectorAll(".earendel-live-status").forEach(function (paragraph) {
      var line = paragraph.children.length === 1 && paragraph.children[0].tagName === "EM" ? paragraph.children[0] : null;
      if (line && paragraph.textContent.trim() === line.textContent.trim()) return;
      paragraph.classList.remove("earendel-live-status");
      paragraph.removeAttribute("data-earendel-status");
    });
    answer.querySelectorAll("p > em:only-child").forEach(function (line) {
      var paragraph = line.parentElement;
      var text = line.textContent;
      var marked = paragraph.classList.contains("earendel-live-status");
      var keep = data ? isStatus(text, data) : marked && paragraph.getAttribute("data-earendel-status") === text;
      if (keep && (!marked || paragraph.getAttribute("data-earendel-status") !== text)) {
        paragraph.classList.add("earendel-live-status");
        paragraph.setAttribute("data-earendel-status", text);
      } else if (!keep && marked) {
        paragraph.classList.remove("earendel-live-status");
        paragraph.removeAttribute("data-earendel-status");
      }
    });
  }
  // A finished job's answer ends with the host's one closed line, a plain <details> whose summary is
  // «What Arc did · N steps · time» (developer_runtime/answer.rs): everything the job did is inside it,
  // the result above it (founder, 2026-11-30). Open WebUI draws it as a Collapsible, a button with
  // aria-expanded and no aria-label straight inside its holder.
  var JOB = /^(?:What Arc did|Cosa ha fatto Arc)(?: · |$)/;
  // The page's own clicks, never taken for the person's (Transcript view keeps what the person opened).
  function drive(head) {
    var view = window.__earendelTranscript;
    if (view && view.click) view.click(head); else head.click();
  }
  function jobBlock(message) {
    var buttons = message.querySelectorAll("button");
    for (var i = 0; i < buttons.length; i++) {
      var button = buttons[i];
      if (button.hasAttribute("aria-label") || !button.hasAttribute("aria-expanded")) continue;
      var title = String(button.textContent || "").replace(/\s+/g, " ").trim();
      if (JOB.test(title)) return {holder: button.parentElement, title: title};
    }
    return null;
  }
  // A header's words without its icons (the spinner of a running block is an <svg> with a <style>).
  function plainWords(node) {
    if (!node.childNodes) return String(node.textContent || "");
    var text = "";
    for (var i = 0; i < node.childNodes.length; i++) {
      var kid = node.childNodes[i];
      if (kid.nodeType === 3) text += kid.nodeValue;
      else if (kid.nodeType === 1 && !/^(svg|style)$/i.test(kid.tagName || "")) text += plainWords(kid);
    }
    return text;
  }
  // The last thought of a reasoning still streaming, on one line: its last heading or sentence, without
  // the quote and emphasis marks (founder, 2026-11-30: something visibly changes while the model thinks).
  function lastThought(text) {
    var lines = String(text || "").split(/\n+/).map(function (line) { return line.replace(/^[\s>#*_-]+|[\s*_]+$/g, "").trim(); }).filter(Boolean);
    var line = lines.length ? lines[lines.length - 1] : "";
    var sentences = line.split(/(?<=[.!?…])\s+/).filter(function (part) { return part.trim().length > 2; });
    var last = (sentences.length ? sentences[sentences.length - 1] : line).replace(/\s+/g, " ").trim();
    if (last.length <= 96) return last;
    // A long sentence still being written: its newest words.
    var tail = last.slice(-95);
    return "…" + tail.slice(tail.indexOf(" ") + 1);
  }
  var THINKING = /^(?:Thinking|Sto pensando)/;
  // The words this page writes in the running turn's language, which the host names in the stack (its
  // request's: an Italian request in the English app said «Thinking…», «Thought for…», «2 steps», live
  // 2026-11-30); the app's language when the host names none.
  function messageLanguage(chat, message, last) {
    var key = "earendel-turn-language:" + chat + "|" + message.id;
    if (message.__earendelLanguageKey !== key) {
      message.__earendelLanguageKey = key;
      message.__earendelEnglish = undefined;
    }
    var active = window.__earendelActiveStack;
    var data = active && active.chat === chat && active.data;
    if (last && data && (!data.message_id || message.id === "message-" + data.message_id) && typeof data.english === "boolean") {
      if (message.__earendelEnglish !== data.english) {
        message.__earendelEnglish = data.english;
        try { localStorage.setItem(key, data.english ? "en" : "it"); } catch (error) {}
      }
    } else if (message.__earendelEnglish === undefined) {
      try {
        var saved = localStorage.getItem(key);
        if (saved) message.__earendelEnglish = saved === "en";
      } catch (error) {}
    }
    return message.__earendelEnglish;
  }
  function say(lang, app, italian, english, values) {
    if (typeof lang !== "boolean") return app;
    return String(lang ? english : italian).replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; });
  }
  // Open WebUI's reasoning title is in the app's language: said in the turn's.
  var DURATION = [["a few seconds", "pochi secondi"], ["seconds", "secondi"], ["a second", "un secondo"], ["second", "secondo"],
    ["a minute", "un minuto"], ["minutes", "minuti"], ["minute", "minuto"], ["an hour", "un\u2019ora"], ["hours", "ore"], ["hour", "ora"]];
  function thoughtTitle(lang, title) {
    if (title === "Reasoning") return say(lang, t("Ragionamento"), "Ragionamento", "Reasoning");
    var lower = title.match(/^Thought for at least (\d+) seconds$/);
    if (lower) return say(lang, t("Pensiero per almeno {{n}} secondi", {n: lower[1]}), "Pensiero per almeno {{n}} secondi", "Thought for at least {{n}} seconds", {n: lower[1]});
    if (typeof lang !== "boolean") return title;
    var en = title.match(/^Thought(?: for (.+))?$/), it = title.match(/^Pensiero(?: per (.+))?$/);
    var swap = function (words, from, to) {
      DURATION.forEach(function (pair) { words = words.replace(new RegExp("\\b" + pair[from] + "\\b"), "\u0000" + pair[to]); });
      return words.replace(/\u0000/g, "");
    };
    if (!lang && en) return en[1] ? "Pensiero per " + swap(en[1], 0, 1) : "Pensiero";
    if (lang && it) return it[1] ? "Thought for " + swap(it[1], 1, 0) : "Thought";
    return title;
  }
  // One reasoning block (Open WebUI's Collapsible, its own header hidden): one closed grey line before it,
  // «Thought for 12 seconds» once done and, while the model thinks, its latest thought. Open WebUI keeps a
  // block's text in the page only while the block is open, so it stays open and this line shows or hides
  // the text (founder, 2026-11-30: collapsed by default, never empty).
  function thought(holder, root, chat, lang) {
    var native = null;
    for (var i = 0; i < holder.children.length; i++) {
      if (holder.children[i].tagName === "BUTTON" && holder.children[i].hasAttribute("aria-expanded")) { native = holder.children[i]; break; }
    }
    var head = holder.__earendelThought;
    if (!head || head.parentElement !== holder.parentElement) {
      if (head && head.parentElement) head.remove();
      head = document.createElement("button");
      head.type = "button";
      head.className = "earendel-thought";
      head.setAttribute("aria-expanded", "false");
      var said = document.createElement("span");
      said.className = "words";
      var chevron = document.createElement("span");
      chevron.className = "chevron";
      chevron.textContent = "\u203a";
      head.appendChild(said);
      head.appendChild(chevron);
      head.addEventListener("click", function () {
        head.setAttribute("aria-expanded", head.getAttribute("aria-expanded") === "true" ? "false" : "true");
        scan(root, chat);
      });
      holder.__earendelThought = head;
      head.__earendelHolder = holder;
      holder.before(head);
    }
    var open = head.getAttribute("aria-expanded") === "true";
    holder.classList.toggle("earendel-reasoning-open", open);
    var title = native ? plainWords(native).replace(/\s+/g, " ").trim() : "";
    var running = !!holder.querySelector(".shimmer") || THINKING.test(title);
    // Open in the page only while its text is needed: the model still thinks, or the person opened it.
    var want = running || open;
    if (native && (native.getAttribute("aria-expanded") === "true") !== want && typeof native.click === "function") drive(native);
    holder.__earendelPerson = null;
    // Its text with its lines (rendered paragraphs carry no newline of their own: textOf()).
    var body = Array.prototype.filter.call(holder.children, function (kid) { return kid !== native; }).map(textOf).join("\n");
    var text = running ? lastThought(body) || say(lang, t("Sto pensando…"), "Sto pensando…", "Thinking…") : thoughtTitle(lang, title) || say(lang, t("Ragionamento"), "Ragionamento", "Reasoning");
    var words = head.children[0];
    if (words && words.textContent !== text) words.textContent = text;
    head.title = text;
    // Named, so the transcript view never takes this line for one of Open WebUI's blocks (blocks()).
    if (head.getAttribute("aria-label") !== text) head.setAttribute("aria-label", text);
  }

  // The running answer's live line (founder, 2026-11-30): what Arc does now in plain words and the time
  // since the request, ticking, under what the answer shows so far; one click opens the activity panel.
  // Only on the chat's last answer while this chat's turn runs, as the last stack poll said it (fresh:
  // a missed poll keeps the stack drawn, never this line under a finished answer); gone once the
  // answer is a job's delivery (its closed «What Arc did» line). The words and the clock are the line
  // above the composer's (status stack, window.__earendelLive).
  function liveLine(message, answer, chat, last, action) {
    var line = answer.querySelector(".earendel-live-line");
    var active = window.__earendelActiveStack;
    var now = Date.now();
    // A poll gives up after 4 s and comes every second: one missed poll keeps the line, two do not.
    var running = last && active && active.chat === chat && (!active.data.message_id || message.id === "message-" + active.data.message_id) && typeof active.since === "number" &&
      typeof active.at === "number" && now - active.at < 6500 && !jobBlock(message);
    if (!running) { if (line) line.remove(); return; }
    var live = window.__earendelLive;
    var actionWords = action || active.data.step || say(active.data.english, t("Sto pensando…"), "Sto pensando…", "Thinking…");
    if (window.__earendelNativeStack) window.__earendelNativeStack(chat, active.data, actionWords);
    var clock = live ? live.elapsed(now - active.since) : Math.floor((now - active.since) / 1000) + " s";
    var text = actionWords + " · " + clock;
    var stack = document.getElementById("earendel-stack");
    var stackLink = stack && stack.querySelector(".earendel-job-line");
    if (stackLink && stackLink.textContent !== text) stackLink.textContent = text;
    if (!line) {
      line = document.createElement("a");
      line.className = "earendel-live-line";
      line.setAttribute("role", "status");
      var spinner = document.createElement("span");
      spinner.className = "spinner";
      spinner.setAttribute("aria-hidden", "true");
      var words = document.createElement("span");
      words.className = "words";
      var chevron = document.createElement("span");
      chevron.className = "chevron";
      chevron.textContent = "\u203a";
      line.appendChild(spinner);
      line.appendChild(words);
      line.appendChild(chevron);
      line.target = "_blank";
      line.rel = "noopener";
    }
    // Right under what the answer shows so far (Open WebUI's #response-content-container), else last.
    var content = answer.querySelector("[id^='response-content-container']");
    var placed = content ? content.nextElementSibling === line : line.parentElement === answer && answer.children[answer.children.length - 1] === line;
    if (!placed) {
      if (line.parentElement) line.remove();
      if (content && content.nextElementSibling) content.nextElementSibling.before(line);
      else (content ? content.parentElement : answer).appendChild(line);
    }
    // The chat's activity, as the line above the composer opens it (a running job's own steps are in the
    // panel, not in this message's blocks).
    var path = "/earendel/open-agents?chat=" + encodeURIComponent(chat);
    if (line.getAttribute("href") !== path) line.setAttribute("href", path);
    if (line.children[1].textContent !== text) line.children[1].textContent = text;
    line.title = t("Attività in background");
  }

  // ToolCallDisplay only mounts its arguments and result while expanded. Its original node is
  // hidden by the transcript stylesheet; the visible disclosure contains only text.
  function readChatCall(node) {
    var label = node.querySelector(".line-clamp-1");
    var name = label && label.querySelector("span");
    if (!name || !name.textContent.trim()) return null;
    name = name.textContent.trim();
    node.__earendelToolName = name;
    var box = node.querySelector(".rounded-2xl.space-y-2");
    var args = Object.create(null), output = null, rawInput = "";
    if (box) Array.from(box.children).forEach(function (part) {
      var rows = part.querySelectorAll(".flex.gap-2.text-xs");
      var pre = part.querySelector("pre");
      if (rows.length) rows.forEach(function (row) {
        if (row.children.length === 2) args[row.children[0].textContent] = row.children[1].textContent;
      });
      else if (pre && part.querySelector(".tool-call-body")) rawInput = pre.textContent;
      else if (pre) output = pre;
    });
    var kind = name === "view_file" || name === "search_document" ? "attachment" : name;
    var subject = "";
    if (kind === "search_web") subject = args.query;
    if (kind === "write_file") subject = args.path;
    if (kind === "fetch_url" && args.url) {
      try { subject = new URL(args.url).hostname; } catch (error) { subject = args.url; }
    }
    if (kind === "attachment" && output) {
      try {
        var result = JSON.parse(output.textContent);
        subject = result.filename || (Array.isArray(result.files) && result.files.map(function (f) { return f.name; }).filter(Boolean).join(", "));
      } catch (error) {}
    }
    return {
      node: node, name: name, kind: kind, args: args, rawInput: rawInput, output: output,
      subject: String(subject || "").replace(/\s+/g, " ").trim().slice(0, 120), running: !!node.querySelector(".shimmer"),
    };
  }

  function actionTitle(call, count, en, running) {
    var subject = call.subject;
    var label = function (enDone, itDone, enLive, itLive, enMany, itMany) {
      if (count > 1) return (en ? enMany : itMany).replace("#", count);
      return running ? (en ? enLive : itLive) + "…" : en ? enDone : itDone;
    };
    switch (call.kind) {
      case "search_web":
        var query = subject ? " for " + subject : "";
        var cerca = subject ? " " + subject : "";
        return label("Searched the web" + query, "Ha cercato sul web" + cerca, "Searching the web" + query, "Cerco sul web" + cerca, count === 2 ? "Searched the web twice" : "Searched the web # times", "Ha cercato # volte sul web");
      case "fetch_url":
        return label("Read " + (subject || "the page"), "Ha letto " + (subject || "la pagina"), "Reading " + (subject || "the page"), "Leggo " + (subject || "la pagina"), "Read # pages", "Ha letto # pagine");
      case "write_file":
        return label("Wrote " + (subject || "a file"), "Ha scritto " + (subject || "un file"), "Writing " + (subject || "a file"), "Scrivo " + (subject || "un file"), "Wrote # files", "Ha scritto # file");
      case "attachment":
        return label((subject ? "Read the attached " + subject : "Read the attachment"), "Ha letto l’allegato" + (subject ? " " + subject : ""), "Reading the attachment", "Leggo l’allegato", "Read attachments # times", "Ha letto gli allegati # volte");
      case "query_table":
        return label("Queried the table", "Ha interrogato la tabella", "Querying the table", "Interrogo la tabella", "Ran # table queries", "Ha interrogato la tabella # volte");
      default:
        var name = call.name.replace(/_/g, " ");
        return label("Used " + name, "Ha usato " + name, "Using " + name, "Uso " + name, "Used " + name + " # times", "Ha usato " + name + " # volte");
    }
  }

  // write_file returns the attachment's receipt after storage succeeds. A retry or a
  // replacement can return the same filename; its individual call still belongs in the trace.
  function writtenFilesTitle(calls, en) {
    var files = new Set();
    calls.forEach(function (call) {
      if (!call.output) return;
      var result;
      try {
        result = JSON.parse(call.output.textContent);
        if (Array.isArray(result)) {
          var part = result.find(function (item) { return item && item.type === "input_text"; });
          result = part && part.text;
        }
        if (typeof result === "string") result = JSON.parse(result);
      } catch (error) {
        // ToolCallDisplay can truncate a long receipt even when the group is closed.
        var more = call.output.parentElement.querySelector("button");
        if (more && !call.output.__earendelExpandedWrite) {
          call.output.__earendelExpandedWrite = true;
          drive(more);
        }
        return;
      }
      if (result && result.ok === true && result.operation === "write_file" && result.file &&
          result.file.id && typeof result.file.name === "string" && result.file.name) files.add(result.file.name);
    });
    if (!files.size) return en ? "File write attempt" : "Tentativo di scrittura";
    return actionTitle({kind: "write_file", subject: files.values().next().value}, files.size, en, false);
  }

  function chatGroups(message, en) {
    var groups = [], last = null, live = "";
    var steps = "[id$='-tc'], [id$='-tool-call']";
    message.querySelectorAll(steps + ", .earendel-reasoning, .markdown-prose, p, ul, ol, blockquote, h1, h2, h3").forEach(function (node) {
      if (!node.matches(steps)) {
        if (!node.closest(steps)) last = null;
        return;
      }
      var call = readChatCall(node);
      if (!call) { last = null; return; }
      if (!last || last[0].kind !== call.kind) { last = []; groups.push(last); }
      last.push(call);
      if (call.running) live = actionTitle(call, 1, en, true);
    });
    var old = new Map(Array.from(message.querySelectorAll(".earendel-chat-tools"), function (row) { return [row.__earendelKey, row]; }));
    groups.forEach(function (calls) {
      var first = calls[0], key = first.node.id + "|" + first.kind;
      var row = old.get(key);
      old.delete(key);
      if (!row) {
        row = document.createElement("details");
        row.className = "earendel-chat-tools";
        row.__earendelKey = key;
        row.appendChild(document.createElement("summary"));
        row.appendChild(document.createElement("pre"));
        row.addEventListener("toggle", function () { fillChatGroup(row, row.__earendelEnglish); });
      }
      row.__earendelEnglish = en;
      row.__earendelCalls = calls;
      if (row.nextElementSibling !== first.node) first.node.before(row);
      var running = calls.find(function (call) { return call.running; });
      var title = running ? actionTitle(running, 1, en, true) :
        first.kind === "write_file" ? writtenFilesTitle(calls, en) : actionTitle(first, calls.length, en, false);
      if (running && calls.length > 1) title += " (" + calls.length + ")";
      if (row.children[0].textContent !== title) row.children[0].textContent = title;
      if (row.open) fillChatGroup(row, en);
    });
    old.forEach(function (row) { row.remove(); });
    return {count: groups.length, live: live};
  }

  function fillChatGroup(row, en) {
    if (!row.open) return;
    var text = row.__earendelCalls.map(function (call) {
      var input = Object.entries(call.args).map(function (entry) { return entry[0] + ": " + entry[1]; }).join("\n") || call.rawInput;
      // Open WebUI truncates long strings until its Show all button is clicked.
      var more = call.output && call.output.parentElement.querySelector("button");
      if (more) drive(more);
      var output = call.output ? call.output.textContent : "";
      return (en ? "Input" : "Ingresso") + "\n" + input + "\n\n" + (en ? "Output" : "Uscita") + "\n" + output;
    }).join("\n\n");
    if (row.children[1].textContent !== text) row.children[1].textContent = text;
  }

  function scan(root, chat) {
    if (!root.querySelectorAll) return;
    var rendered = root.querySelectorAll("[id^='message-']");
    var live = document.getElementById("earendel-stack");
    rendered.forEach(function (message) {
      var answer = message.querySelector(".chat-assistant");
      if (!answer || message.parentElement.closest("[id^='message-']")) return;
      // A reasoning line whose block Open WebUI took away (the delivery replaced the live view) goes too.
      message.querySelectorAll(".earendel-thought").forEach(function (head) {
        var holder = head.__earendelHolder;
        if (!holder || head.nextElementSibling !== holder || !holder.classList.contains("earendel-reasoning")) head.remove();
      });
      var last = rendered[rendered.length - 1] === message;
      var lang = messageLanguage(chat, message, last);
      message.querySelectorAll(".earendel-reasoning").forEach(function (holder) { thought(holder, root, chat, lang); });
      liveStatus(answer, chat);
      var job = jobBlock(message);
      var english = typeof lang === "boolean" ? lang : t("Sto pensando…") === "Thinking…";
      var groups = job ? {count: 0} : chatGroups(message, english);
      liveLine(message, answer, chat, last, groups.live);
      if (job && job.holder) job.holder.classList.add("earendel-activity-block");
      var activity = message.querySelectorAll("[id$='-tc'], [id$='-tool-call'], .earendel-activity-block, .earendel-diff");
      var link = message.querySelector(".earendel-history-link");
      if (groups.count || !activity.length) { if (link) link.remove(); return; }
      // When the host wrote its tally before the tool group, use that summary as the link.
      var firstTool = message.querySelector("[id$='-tc'], [id$='-tool-call']");
      var tally = firstTool && Array.from(message.querySelectorAll("p")).find(function (line) {
        return /^(?:Reads?|Changes?|Changed|Creates?|Created|Runs?|Ran|Makes?|Made|Tries|Tried|Legge|Modifica|Crea|Esegue|Fa|Prova|Ha (?:letto|modificato|creato|eseguito|fatto|provato)) \d+ (?:files?|comand[oi]|commands?|checks?|controll[oi]|pages?|pagin[ae]|web search|ricerc|time|volt)/i.test(line.textContent.trim()) &&
               !!(firstTool.compareDocumentPosition(line) & Node.DOCUMENT_POSITION_PRECEDING);
      });
      // Structured chat tools have their own disclosures. A legacy transcript can have
      // only a tool count, still linking to its recorded activity.
      var count = message.querySelectorAll("[id$='-tc'], [id$='-tool-call']").length;
      var counted = count === 1 ? say(lang, t("1 passo"), "1 passo", "1 step") : say(lang, t("{{n}} passi", {n: count}), "{{n}} passi", "{{n}} steps", {n: count});
      if (!job && !tally && !live && (!count || message.querySelector("[id$='-tool-call']"))) {
        if (link) link.remove();
        return;
      }
      if (tally) tally.classList.add("earendel-activity-block");
      if (!link) {
        link = document.createElement("a");
        link.className = "earendel-history-link earendel-job-line";
        answer.prepend(link);
      }
      // The line takes the place of the host's closed block, under the result; the block stays in the
      // page, hidden, for the panel to read (details()).
      if (job && job.holder && link.nextElementSibling !== job.holder) job.holder.before(link);
      var path = "/earendel/open-agents?chat=" + encodeURIComponent(chat) + "&message=" + encodeURIComponent(message.id);
      if (link.getAttribute("href") !== path) link.href = path;
      if (link.target !== "_blank") { link.target = "_blank"; link.rel = "noopener"; }
      var summary = job ? job.title : tally ? tally.textContent.trim() : counted;
      if (link.textContent !== summary) link.textContent = summary;
      link.title = t("Attività in background");
      // While the answer runs, its tool blocks (a chat answer's; a job's steps are the host's grey lines)
      // are one closed line, «3 steps», right above the live line; none, no line.
      var running = !!live && rendered[rendered.length - 1] === message && !job;
      var hidden = false;
      if (running) {
        hidden = !count;
        if (count && link.textContent !== counted) link.textContent = counted;
        var now = answer.querySelector(".earendel-live-line");
        if (count && now && link.nextElementSibling !== now) now.before(link);
      }
      if (link.hidden !== hidden) link.hidden = hidden;
    });
  }

  // A block's words with its lines: a paragraph, a list item, a code block or a heading on lines of its
  // own (the panel shows them as text; textContent ran a job's steps together into one line).
  function textOf(node) {
    if (!node.childNodes) return String(node.textContent || "").trim();
    var out = "";
    (function walk(n) {
      if (n.nodeType === 3) { out += n.nodeValue; return; }
      if (n.nodeType !== 1 || /^(svg|style|script)$/i.test(n.tagName || "")) return;
      if (/^br$/i.test(n.tagName)) { out += "\n"; return; }
      // A code block is its code (live 2026-11-30: «Collapse / Save / Copy / 9 / 1 / ›» ran into the
      // steps): not its toolbar (CodeBlock.svelte), not the editor's gutters, one line per code line; a
      // diff card is its diff, and the code block it hides is not read again.
      if (n.style && n.style.display === "none") return;
      var classes = n.classList;
      if (classes && classes.contains("cm-gutters")) return;
      if (classes && classes.contains("earendel-diff") && n.dataset && n.dataset.source) { out += "\n" + n.dataset.source + "\n"; return; }
      if (classes && classes.contains("cm-content")) {
        out += "\n" + Array.prototype.map.call(n.children || [], function (line) { return line.textContent; }).join("\n") + "\n";
        return;
      }
      if (classes && classes.contains("sticky") && n.querySelector && n.querySelector(".copy-code-button")) return;
      var block = /^(p|div|li|pre|h[1-6]|blockquote|ul|ol|table|tr|button|summary)$/i.test(n.tagName || "");
      if (block) out += "\n";
      for (var i = 0; i < n.childNodes.length; i++) walk(n.childNodes[i]);
      if (block) out += "\n";
    })(node);
    return out.replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
  }

  // Return the selected answer's own activity, even for chats written by older releases without
  // a journal identity. Every disclosure is opened through Open WebUI and its text stays plain.
  async function details(messageID, chat) {
    if (location.pathname !== "/c/" + chat) return "";
    var message = messageID && document.getElementById(messageID);
    if (message && message.closest("#messages-container")) {
      var nodes = Array.from(message.querySelectorAll("[id$='-tc'], [id$='-tool-call'], .earendel-activity-block, .earendel-diff"));
      // A diff inside the job's closed block is read with the block, once.
      nodes = nodes.filter(function (node) { return !nodes.some(function (other) { return other !== node && other.contains(node); }); });
      nodes.forEach(function (node) {
        var heading = node.querySelector(":scope > [role=button], :scope > button[aria-expanded]");
        if (heading && heading.getAttribute("aria-expanded") !== "true" && !node.querySelector(".rounded-2xl.space-y-2")) drive(heading);
      });
      await new Promise(function (resolve) { setTimeout(resolve, 0); });
      return nodes.map(function (node) { return (node.dataset && node.dataset.source) || textOf(node); }).filter(Boolean).join("\n\n");
    }
    var active = window.__earendelActiveStack;
    if (!active || active.chat !== chat) return "";
    var data = active.data;
    return [data.goal].concat((data.plan || []).map(function (r) { return r.step; }),
      (data.requirements || []).concat(data.connectors || []).map(function (r) { return r.text; }),
      [data.step, data.detail]).filter(Boolean).join("\n");
  }
  window.__earendelPanelTranscript = {scan: scan, details: details, isStatus: isStatus, textOf: textOf};
})();
// End native right panels.

// The wrench counts selected tool groups. The integrations menu counts available groups.
(function () {
  var dom = window.__earendelDom;
  if (!dom || typeof dom.within !== "function" || typeof document === "undefined" || !document.documentElement) return;
  var t = window.__earendelText;
  var badge = '#message-input-container button:is([aria-label="Available Tools"],[aria-label="Strumenti disponibili"],[data-earendel-tool-groups])';
  var totals = '[role="menu"] button span.ml-0\\.5';
  function nameBadge(button) {
    var count = button.querySelector('span.text-sm');
    if (!count || !/^\d+$/.test(count.textContent.trim())) return;
    if (!button.hasAttribute('data-earendel-tool-groups')) {
      function describeGroups() {
        var tip = button.parentElement && button.parentElement._tippy;
        if (tip) tip.setContent(t("Gruppi attivi nella chat"));
      }
      button.addEventListener('pointerenter', describeGroups);
      button.addEventListener('focus', describeGroups);
    }
    count.hidden = true;
    count.id = 'earendel-chat-tool-group-count';
    button.setAttribute('data-earendel-tool-groups', '');
    button.setAttribute('aria-label', t("Gruppi attivi nella chat"));
    button.setAttribute('aria-describedby', count.id);
  }
  function nameTotal(count) {
    var trigger = document.getElementById('integration-menu-button');
    var dropdown = trigger && trigger.closest('[aria-haspopup="true"]');
    if (!dropdown || dropdown.getAttribute('aria-expanded') !== 'true') return;
    var label = count.previousSibling;
    while (label && label.nodeType === 3 && !label.nodeValue.trim()) label = label.previousSibling;
    if (!label || label.nodeType !== 3 || !/^(?:Tools|Strumenti)$/.test(label.nodeValue.trim())) return;
    label.nodeValue = t("Gruppi disponibili nella chat") + ' ';
  }
  function scan(nodes) {
    dom.within(nodes, badge).forEach(nameBadge);
    dom.within(nodes, totals).forEach(nameTotal);
  }
  dom.on(scan);
  scan([document.documentElement]);
})();

// The composer's "+" menu (Open WebUI 0.11.4's InputMenu), checked item by item in its code (final26):
// - Carica File / Upload Files: the file picker; kept, as "Allega un file dal Mac".
// - Allega pagina web / Attach Webpage: Open WebUI fetches the address itself; kept, named for it.
// - Riferimenti chat / Reference Chats: attaches another of your chats as context; kept, named for it.
// - Capture: the browser's screen capture, which the app's web view does not offer: removed.
// - Allega file / Attach Files: the library of files already uploaded, a near twin of the first: removed.
// - Allega note, Allega conoscenza: Open WebUI's notes and knowledge bases, which Earendel does not use
//   (documents live in the projects, what Arc remembers in Memoria): removed.
// Items are found by their label (Italian or English, as Open WebUI shows them) whenever the menu
// opens; labels are text, never markup.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var HIDDEN = ["Capture", "Cattura", "Allega file", "Attach Files", "Allega note", "Attach Notes", "Allega conoscenza", "Attach Knowledge"];
  var NAMES = {
    "Carica File": t("Allega un file dal Mac"), "Upload Files": t("Allega un file dal Mac"),
    "Allega pagina web": t("Allega una pagina web (indirizzo)"), "Attach Webpage": t("Allega una pagina web (indirizzo)"),
    "Riferimenti chat": t("Allega un'altra chat"), "Reference Chats": t("Allega un'altra chat"),
  };
  var ITEM = '[class*="h-[1.6875rem]"]';

  function textNodes(element) {
    var found = [];
    var walk = function (node) {
      if (node.nodeType === 3) found.push(node);
      Array.prototype.forEach.call(node.childNodes || [], walk);
    };
    walk(element);
    return found;
  }

  function tidy(root) {
    tidyItems((root || document).querySelectorAll(ITEM));
  }

  function tidyItems(items) {
    for (var i = 0; i < items.length; i++) {
      var item = items[i];
      // The menu's own box (DropdownMenu.svelte) carries "[&>button]:h-[1.6875rem]" in its class and
      // holds every label: hiding it hid the whole menu (final27c). Only an item with no item inside.
      if (typeof item.querySelector === "function" && item.querySelector(ITEM)) continue;
      var texts = textNodes(item);
      for (var j = 0; j < texts.length; j++) {
        var label = String(texts[j].nodeValue || "").trim();
        if (HIDDEN.indexOf(label) !== -1) {
          item.style.display = "none";
          item.setAttribute("aria-hidden", "true");
        } else if (NAMES[label]) {
          texts[j].nodeValue = NAMES[label];
        }
      }
    }
  }

  // Only the items the frame added (or whose label it changed): a menu is drawn when it opens.
  if (typeof window !== "undefined" && window.__earendelDom) {
    var dom = window.__earendelDom;
    dom.on(function (nodes) { if (nodes.length) tidyItems(dom.within(nodes, ITEM)); });
    tidy(document);
  } else if (typeof MutationObserver === "function" && document.documentElement) {
    var pending = false;
    new MutationObserver(function () {
      if (pending) return;
      pending = true;
      setTimeout(function () { pending = false; tidy(document); }, 0);
    }).observe(document.documentElement, {childList: true, subtree: true});
  } else {
    setInterval(function () { tidy(document); }, 500);
  }
  window.__earendelInputMenu = {tidy: tidy, HIDDEN: HIDDEN, NAMES: NAMES};
})();

// Dates in the chat's language (final27c): Open WebUI 0.11.4 writes the time under a message with
// toLocaleString(undefined, …) (utils formatMessageTimestamp), in the web view's language, which
// follows macOS's first language: «2 Nov at 13:28» in an Italian chat on a Mac set to en-IT. A date
// asked without a locale takes the one chosen in the chat (localStorage "locale", Open WebUI's i18n);
// an explicit locale, no choice or one the engine refuses keep the page's own behaviour.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  function chosen() {
    try { return localStorage.getItem("locale") || ""; } catch (e) { return ""; }
  }
  ["toLocaleString", "toLocaleDateString", "toLocaleTimeString"].forEach(function (name) {
    var original = Date.prototype[name];
    if (!original || original.__earendel) return;
    var wrapped = function (locales, options) {
      var locale = locales === undefined ? chosen() : "";
      if (locale) {
        try { return original.call(this, locale, options); } catch (e) { /* not a locale: the page's own */ }
      }
      return original.apply(this, arguments);
    };
    wrapped.__earendel = true;
    Date.prototype[name] = wrapped;
  });
})();

// Voice errors in words (prova guidata 2026-11-27, defect 11): a refused reading aloud showed Open
// WebUI's «External: 503, message='Service Unavailable', url=…». Open WebUI keeps only the engine's
// status, not its sentence, so a failed speech or transcription request of this page answers with a
// sentence the person reads, in the chat's language; every other request passes as it is.
(function () {
  if (typeof window === "undefined" || typeof window.fetch !== "function" || typeof Response === "undefined") return;
  var t = window.__earendelText || function (text) { return text; };
  var original = window.fetch;
  function kind(input) {
    var href = typeof input === "string" ? input : (input && input.url) || "";
    var path = "";
    try { path = new URL(href, window.location.href).pathname; } catch (e) { return null; }
    if (/\/api\/v1\/audio\/speech$/.test(path)) return "speech";
    if (/\/api\/v1\/audio\/transcriptions$/.test(path)) return "listen";
    return null;
  }
  window.fetch = function (input, init) {
    var which = kind(input);
    var answer = original.apply(this, arguments);
    if (!which) return answer;
    return answer.then(function (response) {
      if (response.ok) return response;
      var words = which === "speech"
        ? t("Arc non riesce a parlare adesso: la voce non è partita, di solito perché la memoria del Mac è piena. La risposta resta scritta nella chat.")
        : t("Arc non riesce ad ascoltare adesso: la dettatura non è partita, di solito perché la memoria del Mac è piena. Riprova tra poco, o scrivi il messaggio.");
      return new Response(JSON.stringify({detail: words}), {status: response.status, headers: {"Content-Type": "application/json"}});
    });
  };
})();

// Stays at the bottom (prova guidata 2026-11-28, defect 12 a: while Arc worked the chat did not
// follow, and sometimes jumped back up). Open WebUI recomputes «follow» from every scroll event of
// #messages-container (within 5 px of the bottom), so a scroll the page made itself — a block
// re-rendering, a smooth scroll in flight — switched following off and later growth left the view
// behind. Here only the person's own input stops following: the wheel or a finger moving up, Page
// Up/Arrow Up/Home outside a text field, the scrollbar dragged up, a step opened to read it. Reaching
// the bottom again, or opening another chat, follows again; while following, every change of the
// messages keeps the view at the bottom.
(function () {
  if (typeof document === "undefined" || typeof MutationObserver === "undefined") return;
  var NEAR = 24;
  var following = true, dragging = false, queued = false, touchY = null;
  var path = location.pathname;
  function list() { return document.getElementById("messages-container"); }
  function gap(el) { return el.scrollHeight - el.scrollTop - el.clientHeight; }
  function inside(node) { var el = list(); return !!(el && node && el.contains(node)); }
  function chatChanged() {
    if (location.pathname === path) return;
    path = location.pathname;
    following = true;
  }
  function pin() {
    queued = false;
    chatChanged();
    var el = list();
    if (el && following && gap(el) > 1) el.scrollTop = el.scrollHeight;
  }
  function soon() {
    if (queued) return;
    queued = true;
    requestAnimationFrame(pin);
  }
  function stop() { chatChanged(); following = false; }
  // A wheel or key upwards on a list already at its top moves nothing: following goes on.
  function up() { var el = list(); if (el && el.scrollTop > 0) stop(); }
  function maybeBack() {
    requestAnimationFrame(function () { var el = list(); if (el && gap(el) <= NEAR) following = true; });
  }
  function typing(t) {
    return !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName || ""));
  }
  var opts = {capture: true, passive: true};
  document.addEventListener("wheel", function (e) {
    if (!inside(e.target)) return;
    if (e.deltaY < 0) up(); else maybeBack();
  }, opts);
  document.addEventListener("touchstart", function (e) {
    touchY = e.touches && e.touches[0] ? e.touches[0].clientY : null;
  }, opts);
  document.addEventListener("touchmove", function (e) {
    if (!inside(e.target) || touchY === null || !e.touches || !e.touches[0]) return;
    var y = e.touches[0].clientY;
    if (y > touchY + 2) up(); else if (y < touchY - 2) maybeBack();
    touchY = y;
  }, opts);
  document.addEventListener("keydown", function (e) {
    if (typing(e.target)) return;
    if (e.key === "PageUp" || e.key === "ArrowUp" || e.key === "Home") up();
    else if (e.key === "PageDown" || e.key === "ArrowDown" || e.key === "End" || e.key === " ") maybeBack();
  }, true);
  document.addEventListener("pointerdown", function (e) {
    var el = list();
    if (el && e.target === el) dragging = true; // the scrollbar belongs to the list itself
  }, true);
  document.addEventListener("pointerup", function () { dragging = false; }, true);
  document.addEventListener("click", function (e) {
    // The page's own clicks (the transcript level opening blocks) are not the person reading up.
    if (e.isTrusted === false) return;
    var t = e.target;
    if (inside(t) && t.closest && t.closest("button[aria-expanded], summary")) stop();
  }, true);
  document.addEventListener("scroll", function (e) {
    var el = list();
    if (!el || e.target !== el) return;
    if (dragging) following = gap(el) <= NEAR;
    else if (gap(el) <= 2) following = true;
  }, true);
  document.addEventListener("load", soon, true); // an image that arrives grows the list
  function start() {
    new MutationObserver(soon).observe(document.body, {childList: true, subtree: true, characterData: true});
  }
  if (document.body) start(); else document.addEventListener("DOMContentLoaded", start);
})();

// Steps arrive (founder, 2026-11-27: «comparsa fluida» of a job's items, like a terminal agent's).
// Open WebUI keeps a message's blocks by their position and mounts only the new ones, so a block
// added to the latest answer gets a short fade and rise once; inline text, earlier answers and the
// page's first load stay still. Reduce Motion (the Mac's, or Impostazioni's rule that cancels every
// animation) leaves it still too.
(function () {
  if (typeof document === "undefined" || typeof MutationObserver === "undefined") return;
  var started = Date.now();
  var BLOCKS = {DIV: 1, DETAILS: 1, P: 1, UL: 1, OL: 1, LI: 1, PRE: 1, TABLE: 1, H1: 1, H2: 1, H3: 1, H4: 1, BLOCKQUOTE: 1, BUTTON: 1};
  var CSS = "@keyframes earendel-arrive{from{opacity:0;transform:translateY(6px)}to{opacity:1;transform:none}}" +
    ".earendel-arrive{animation:earendel-arrive .28s ease-out both}" +
    "@media (prefers-reduced-motion: reduce){.earendel-arrive{animation:none}}" +
    // A step without arguments or output opens on nothing: no empty box (defect 12 c).
    ".rounded-2xl.p-2\\.5:empty{display:none}";
  function style() {
    if (document.getElementById("earendel-arrive-style")) return;
    var s = document.createElement("style");
    s.id = "earendel-arrive-style";
    s.textContent = CSS;
    (document.head || document.documentElement).appendChild(s);
  }
  function inside(node, root) {
    for (var n = node.parentElement; n && n !== root; n = n.parentElement) {
      if (n.classList && n.classList.contains("earendel-arrive")) return true;
    }
    return false;
  }
  function arrive(records) {
    var nodes = [];
    records.forEach(function (record) { for (var i = 0; i < record.addedNodes.length; i++) nodes.push(record.addedNodes[i]); });
    arriveNodes(nodes);
  }
  function arriveNodes(nodes) {
    if (Date.now() - started < 2000) return;
    var answers = document.getElementsByClassName("chat-assistant");
    var last = answers.length ? answers[answers.length - 1] : null;
    if (!last) return;
    for (var i = 0; i < nodes.length; i++) {
      var node = nodes[i];
      if (node.nodeType !== 1 || !BLOCKS[node.tagName] || !last.contains(node) || inside(node, last)) continue;
      node.classList.add("earendel-arrive");
    }
  }
  function start() {
    style();
    if (typeof window !== "undefined" && window.__earendelDom) window.__earendelDom.on(arriveNodes);
    else new MutationObserver(arrive).observe(document.body, {childList: true, subtree: true});
  }
  if (document.body) start(); else document.addEventListener("DOMContentLoaded", start);
})();

// Voice conversation microphone (final28): Open WebUI 0.11.4's call («In ascolto…», CallOverlay.svelte)
// asks for the microphone with echoCancellation, so WebKit captures through Apple's voice processing.
// On the founder's Universal Audio Thunderbolt interface (34 inputs) that processing hands the page
// digital silence (its own report: uplink rms −119.8 dB for the whole call, 2026-11-03), so Open
// WebUI never heard a word and never sent one: no transcription request in any log. Every audio-only
// request now gets a stream made here:
// - a stream that stays below −100 dBFS (no real microphone is that quiet) is asked for again
//   without voice processing; if that is dead too, the page says so instead of listening forever;
// - a gate passes the voice and gives zeros between words, so Open WebUI's own rule (any frequency
//   above −55 dB is sound, 2 s below it ends the sentence) works over fans and a room's noise;
// - without voice processing nothing cancels Arc's voice from the speakers, so the microphone is
//   closed while Arc speaks (interrupting by voice needs the processing).
// final28e live (12:38–12:40): Apple's processing took 2.2 s to start, and the page gave up on it
// after 1.5 s; the plain capture then ran 35 s and Open WebUI still heard nothing. Without
// autoGainControl a preamp at low gain gives a voice far under the −60 dBFS the gate asked for and
// the −55 dB Open WebUI listens for. So the processing gets 3.5 s; without it the gate opens on a
// voice ≈ 10 dB over the room down to −80 dBFS and a gain lifts the voice to about −26 dBFS; after
// one dead processed stream, later calls in the page ask for the plain microphone at once.
// The page sends its numbers (levels in dBFS, gate, gain, which input) once a second to the app,
// which writes them to Application Support/Earendel/voice.log (VoiceLog.swift).
// The levels of the microphone and of Arc's voice (the page's #audioElement) feed the voice orb.
(function () {
  if (typeof navigator === "undefined" || !navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return;
  var devices = navigator.mediaDevices;
  if (devices.getUserMedia.__earendel) return;
  var original = devices.getUserMedia.bind(devices);
  var TICK = 0.05;            // seconds between two looks at the levels (WebKit slows timers in a
                              // covered window: every rule counts the time that really passed)
  var DEAD = 1e-5;            // −100 dBFS
  var DEAD_AFTER = 3.5;       // seconds of a dead stream before asking again
  var VOICE = 1e-3;           // −60 dBFS: quieter than this is never speech, after the processing
  var QUIET = 1e-4;           // −80 dBFS: the same without it, where no gain lifted the voice
  var TARGET = 0.05;          // −26 dBFS: where the gain puts a plain voice
  var MAX_GAIN = 1000;        // +60 dB at most
  var OVER_FLOOR = 3.2;       // ≈ 10 dB over the room's noise
  var HOLD = 0.5;             // the gate stays open between syllables
  var ECHO_HOLD = 0.3;        // and stays closed this long after Arc's voice stops
  var PLAIN = {echoCancellation: false, noiseSuppression: false, autoGainControl: false};
  // closed: the call's microphone was closed under it (another chat, a hidden page, the input gone):
  // Open WebUI keeps its one stream for the whole call, so it would show «Listening…» on nothing.
  var voice = {mic: 0, out: 0, live: false, dead: false, plain: false, speaking: false, closed: false};
  var context = null;
  var processingDead = false; // a processed stream was dead in this page: ask without it at once
  // H-030 (live final28p): after «Termina» and ⌘N the log had no «stop»: Open WebUI did not stop the
  // track it was given. Every open microphone also stops when the page leaves its chat or is hidden.
  var open = [];
  function stopAll(why) {
    open.slice().forEach(function (end) { end(why); });
  }

  function audioOnly(constraints) { return !!(constraints && constraints.audio && !constraints.video); }
  function plain(constraints) {
    var audio = typeof constraints.audio === "object" ? Object.assign({}, constraints.audio) : {};
    return {audio: Object.assign(audio, PLAIN)};
  }
  // The gate: the room's floor falls at once with the level and rises about 3 dB a second, so a
  // steady noise closes it within seconds and a voice ≈ 10 dB over the floor opens it.
  function gate(state, rms, dt, least) {
    if (!(state.floor > 0)) state.floor = Math.max(rms, DEAD);
    if (rms < state.floor) state.floor = Math.max(rms, DEAD);
    else state.floor = Math.min(0.05, state.floor * Math.pow(2, dt * 0.5));
    var loud = rms > Math.max(state.floor * OVER_FLOOR, least || VOICE);
    state.hold = loud ? HOLD : Math.max(0, (state.hold || 0) - dt);
    state.open = loud || state.hold > 0;
    return state.open;
  }
  function level(analyser, buffer) {
    analyser.getFloatTimeDomainData(buffer);
    var sum = 0, peak = 0;
    for (var i = 0; i < buffer.length; i++) {
      var v = buffer[i];
      sum += v * v;
      if (v > peak) peak = v; else if (-v > peak) peak = -v;
    }
    return {rms: Math.sqrt(sum / buffer.length), peak: peak};
  }
  function db(v) { return v > 0 ? Math.round(200 * Math.log(v) / Math.LN10) / 10 : -200; }
  // To the app (VoiceLog.swift): numbers, booleans and the input's name, nothing the person said.
  function report(event, fields) {
    try {
      var handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.earendelVoice;
      if (handler) handler.postMessage(Object.assign({event: event}, fields || {}));
    } catch (e) { /* no app: nothing to write */ }
  }
  function audioContext() {
    if (context) return context;
    var Ctor = window.AudioContext || window.webkitAudioContext;
    if (!Ctor) return null;
    context = new Ctor();
    return context;
  }
  // Arc's voice: Open WebUI plays every spoken sentence in #audioElement from a blob. Its sound is
  // never routed through Web Audio (WebKit's media-element source gave zeros on a test page, which
  // would silence Arc): the same blob is decoded once into a loudness envelope, 20 values a second,
  // read at the element's currentTime.
  var RATE = 20, envelopes = {}, order = [], envelope = null, watched = null;
  function envelopeOf(data, sampleRate) {
    var step = Math.max(1, Math.round(sampleRate / RATE)), out = new Float32Array(Math.ceil(data.length / step));
    for (var i = 0; i < out.length; i++) {
      var sum = 0, n = 0;
      for (var j = i * step; j < Math.min(data.length, (i + 1) * step); j++) { sum += data[j] * data[j]; n++; }
      out[i] = n ? Math.sqrt(sum / n) : 0;
    }
    return out;
  }
  function watchOutput(ctx) {
    var element = document.getElementById("audioElement");
    if (!element || element === watched || !element.addEventListener) return;
    watched = element;
    element.addEventListener("play", function () {
      var src = element.currentSrc || element.src;
      envelope = envelopes[src] || null;
      if (envelope || !src || typeof fetch !== "function" || !ctx.decodeAudioData) return;
      fetch(src).then(function (response) { return response.arrayBuffer(); }).then(function (bytes) {
        return new Promise(function (ok, no) { ctx.decodeAudioData(bytes, ok, no); });
      }).then(function (audio) {
        var out = envelopeOf(audio.getChannelData(0), audio.sampleRate);
        envelopes[src] = out;
        order.push(src);
        while (order.length > 16) delete envelopes[order.shift()];
        if ((element.currentSrc || element.src) === src) envelope = out;
      }).catch(function () { /* no envelope: Arc still speaks, the orb ripples less */ });
    });
  }
  // Prova guidata 2026-11-27: «Read aloud» was silent after the microphone had been used, while the
  // host answered every sentence and nothing said what WebKit did with them. From the page's start,
  // before any call, the element reports each sentence to voice.log: play asked, playing, ended, an
  // error's code, a refused play()'s name, and the volume, mute and whether the call's context runs.
  var reported = null;
  function reportOutput() {
    var element = document.getElementById("audioElement");
    if (!element || element === reported || !element.addEventListener) return;
    reported = element;
    function say(what, extra) {
      report("out", Object.assign({what: what, volume: Number(element.volume), muted: !!element.muted, paused: !!element.paused,
        ready: Number(element.readyState) || 0, running: !!(context && context.state === "running")}, extra || {}));
    }
    ["playing", "ended", "stalled"].forEach(function (name) { element.addEventListener(name, function () { say(name); }); });
    element.addEventListener("error", function () { say("error", {code: element.error ? Number(element.error.code) || 0 : 0}); });
    if (typeof element.play === "function") {
      var play = element.play;
      element.play = function () {
        var result = play.apply(element, arguments);
        say("play");
        if (result && typeof result.then === "function") {
          result.then(null, function (e) { say("rejected", {name: String(e && e.name || "")}); });
        }
        return result;
      };
    }
  }
  reportOutput();
  setInterval(reportOutput, 1000);
  function outputLevel() {
    if (!watched || !envelope || watched.paused || watched.muted) return 0;
    return envelope[Math.floor(watched.currentTime * RATE)] || 0;
  }

  function wrap(raw, constraints, plainFirst) {
    var ctx = audioContext();
    if (!ctx || !ctx.createMediaStreamDestination) return raw;
    if (ctx.state !== "running" && ctx.resume) ctx.resume();
    watchOutput(ctx);
    var analyser = ctx.createAnalyser();
    analyser.fftSize = 1024;
    var buffer = new Float32Array(analyser.fftSize);
    // The gate decides a tick late: the voice waits as long, so a word's start is not cut.
    var delay = ctx.createDelay(1);
    delay.delayTime.value = TICK + 0.02;
    var valve = ctx.createGain();
    valve.gain.value = 0;
    var boost = ctx.createGain();
    boost.gain.value = 1;
    var destination = ctx.createMediaStreamDestination();
    delay.connect(boost);
    boost.connect(valve);
    valve.connect(destination);
    var source = null, deadFor = 0, retried = false, stopped = false, echo = 0, gain = 1, spoken = 0, since = 0;
    var state = {floor: 0, hold: 0, open: false};
    var clock = typeof performance !== "undefined" && performance.now ? function () { return performance.now(); } : function () { return Date.now(); };
    var last = clock();
    function attach(stream) {
      if (source) source.disconnect();
      raw = stream;
      source = ctx.createMediaStreamSource(stream);
      source.connect(analyser);
      source.connect(delay);
      deadFor = 0;
      var input = stream.getAudioTracks ? stream.getAudioTracks()[0] : null;
      // The input unplugged or taken by macOS: the stream ends on its own.
      if (input && input.addEventListener) input.addEventListener("ended", function () { if (raw === stream) end("ended"); });
      var settings = input && input.getSettings ? input.getSettings() : {};
      report("open", {plain: voice.plain, label: String(input && input.label || "").slice(0, 80),
        channels: settings.channelCount || 0, rate: settings.sampleRate || 0, context: ctx.sampleRate || 0});
    }
    function stopRaw() { raw.getTracks().forEach(function (track) { track.stop(); }); }
    voice.live = true; voice.dead = false; voice.closed = false; voice.plain = !!plainFirst;
    attach(raw);
    var timer = setInterval(function () {
      if (stopped) return;
      var at = clock(), dt = Math.min(1, Math.max(0.001, (at - last) / 1000));
      last = at;
      var heard = level(analyser, buffer);
      voice.out = outputLevel();
      voice.speaking = !!(watched && !watched.paused && !watched.muted);
      echo = voice.speaking ? ECHO_HOLD : Math.max(0, echo - dt);
      // A suspended context reads zeros too: only a running one can tell a dead stream.
      if (heard.peak >= DEAD) { deadFor = 0; voice.dead = false; } else if (ctx.state === "running") deadFor += dt;
      if (deadFor >= DEAD_AFTER && !retried) {
        // The other way of asking: without the processing, or with it if the plain one was dead.
        retried = true;
        if (!plainFirst) processingDead = true;
        report("retry", {plain: !plainFirst, after: Math.round(deadFor * 10) / 10});
        stopRaw();
        original(plainFirst ? constraints : plain(constraints)).then(function (stream) {
          if (stopped) { stream.getTracks().forEach(function (track) { track.stop(); }); return; }
          voice.plain = !plainFirst;
          attach(stream);
        }, function () { voice.dead = true; report("dead", {refused: true}); });
      } else if (deadFor >= DEAD_AFTER && !voice.dead) {
        voice.dead = true;
        report("dead", {refused: false});
      }
      var closed = voice.plain && echo > 0;
      voice.mic = closed ? 0 : heard.rms;
      var open = !closed && gate(state, heard.rms, dt, voice.plain ? QUIET : VOICE);
      // Without the processing nothing sets the level: the voice's own loudness (fast up, about
      // 3 dB a second down while it speaks) decides the gain.
      if (voice.plain && open && heard.rms > (state.floor || 0) * OVER_FLOOR) {
        spoken = Math.max(heard.rms, spoken * Math.pow(0.5, dt * 0.5));
        gain = Math.min(MAX_GAIN, Math.max(1, TARGET / spoken));
      } else if (!voice.plain) {
        gain = 1;
      }
      boost.gain.setTargetAtTime(gain, ctx.currentTime, 0.02);
      valve.gain.setTargetAtTime(open ? 1 : 0, ctx.currentTime, 0.01);
      since += dt;
      if (since >= 1) {
        since = 0;
        report("level", {rms: db(heard.rms), peak: db(heard.peak), floor: db(state.floor), gain: Math.round(gain * 10) / 10,
          sent: db(open ? heard.rms * gain : 0), open: !!open, plain: voice.plain, dead: voice.dead,
          speaking: voice.speaking, running: ctx.state === "running"});
      }
    }, TICK * 1000);
    var track = destination.stream.getAudioTracks()[0];
    function end(why) {
      if (stopped) return;
      stopped = true;
      open = open.filter(function (other) { return other !== end; });
      clearInterval(timer);
      stopRaw();
      if (source) source.disconnect();
      voice.live = false; voice.mic = 0;
      if (why) voice.closed = true;
      report("stop", why ? {why: why} : {});
    }
    open.push(end);
    if (track) {
      var stop = track.stop.bind(track);
      track.stop = function () {
        end();
        stop();
      };
    }
    return destination.stream;
  }

  var wrapped = function (constraints) {
    if (!audioOnly(constraints)) return original(constraints);
    var plainFirst = processingDead;
    var asked = plainFirst ? original(plain(constraints)).catch(function () { plainFirst = false; return original(constraints); })
      : original(constraints);
    return asked.then(function (raw) {
      try { return wrap(raw, constraints, plainFirst); } catch (e) { return raw; }
    });
  };
  wrapped.__earendel = true;
  devices.getUserMedia = wrapped;
  // Another chat (⌘N, a session in the sidebar) or a hidden page: no microphone stays open. A new
  // chat («/») saved under its id («/c/<id>») by its first question is the same chat (defect 13,
  // prova guidata 2026-11-28: the call's microphone closed after its first answer).
  if (typeof history !== "undefined" && typeof location !== "undefined") {
    var shown = location.pathname;
    var moved = function () {
      var now = location.pathname;
      if (now === shown) return;
      var saved = shown === "/" && /^\/c\/[^/]+$/.test(now);
      shown = now;
      if (!saved) stopAll("navigation");
    };
    ["pushState", "replaceState"].forEach(function (name) {
      var go = history[name];
      if (typeof go !== "function") return;
      history[name] = function () { var result = go.apply(history, arguments); moved(); return result; };
    });
    if (window.addEventListener) window.addEventListener("popstate", moved);
  }
  if (window.addEventListener) window.addEventListener("pagehide", function () { stopAll("pagehide"); });
  window.__earendelVoice = {state: voice, gate: gate, plain: plain, envelopeOf: envelopeOf, stopAll: stopAll};
})();

// Voice orb (final29): the call's Arc logo becomes a ring of light in space colours, designed with
// the founder on 2026-11-04 (no disc, it lies on the window in dark and light themes). One ring
// bends slowly in 3D; the fan of colour is the same ring seen a moment earlier along its own path,
// 28 times (a long exposure), so the shape always moves as one body and never jumps. States are
// targets the ring springs to, never crossfades: idle it leans back and breathes; listening it faces
// the person and opens; thinking (Open WebUI's spinner) it tilts, the fan widens and turns violet;
// speaking it warms to amber. The voice drives an envelope (fast attack, slow release) and a short
// pulse on each syllable. One fragment shader, 30 frames a second at most, only while the call is
// open and the page visible; with Reduce Motion one still frame per state.
(function () {
  if (typeof document === "undefined" || typeof window === "undefined" || typeof document.createElement !== "function" ||
      typeof document.querySelector !== "function") return;
  var t = window.__earendelText || function (text) { return text; };

  // The orb's state from what the call shows and hears.
  function orbState(spinner, voice) {
    if (voice && voice.speaking) return "speaking";
    if (spinner) return "thinking";
    if (voice && voice.live && !voice.dead) return "listening";
    return "idle";
  }
  // fan: how far the earlier rings spread; tilt: radians away from facing the person; speed: how fast
  // the ring travels along its path; warm and violet: colour; glow: brightness.
  var TARGETS = {
    idle:      {fan: 0.8,  radius: 0.62, tilt: 0.95, lag: 0.9, speed: 0.35, warm: 0.15, violet: 0.1,  glow: 0.9},
    listening: {fan: 0.55, radius: 0.66, tilt: 0.35, lag: 0.7, speed: 0.45, warm: 0.05, violet: 0,    glow: 1.1},
    thinking:  {fan: 1.3,  radius: 0.58, tilt: 1.05, lag: 1.7, speed: 1.0,  warm: 0.1,  violet: 1,    glow: 1.05},
    speaking:  {fan: 0.7,  radius: 0.65, tilt: 0.45, lag: 0.8, speed: 0.5,  warm: 1,    violet: 0.05, glow: 1.15}
  };
  // A critically damped spring: the ring eases into a new state and never overshoots or snaps.
  function spring(value, velocity, goal, dt) {
    var w = 1.6, a = w * w * (goal - value) - 2 * w * velocity;
    velocity += a * dt;
    return {value: value + velocity * dt, velocity: velocity};
  }
  // The voice envelope: rises in ≈35 ms, falls in ≈380 ms, like a heartbeat rather than a meter.
  function envelope(env, level, dt) {
    return env + (level - env) * (1 - Math.exp(-dt / (level > env ? 0.035 : 0.38)));
  }

  var VS = "attribute vec2 aP; void main() { gl_Position = vec4(aP, 0.0, 1.0); }";
  var FS = [
    "precision highp float;",
    "uniform vec2 uRes;",
    "uniform float uT, uClk, uLag, uFan, uTilt, uR, uEnv, uKick, uWarm, uVio, uBr, uLight;",
    // Along the fan: cyan, blue, indigo, then a warm orange at its far edge.
    "vec3 pal(float x) {",
    "  vec3 c1 = vec3(0.3, 0.88, 1.0), c2 = vec3(0.08, 0.5, 1.0), c3 = vec3(0.32, 0.2, 1.0), c4 = vec3(1.0, 0.4, 0.1);",
    "  return x < 0.3 ? mix(c1, c2, x / 0.3) : x < 0.65 ? mix(c2, c3, (x - 0.3) / 0.35) : mix(c3, c4, (x - 0.65) / 0.35);",
    "}",
    "void main() {",
    "  vec2 p = (gl_FragCoord.xy / uRes) * 2.0 - 1.0; vec3 acc = vec3(0.0);",
    "  for (int i = 0; i < 28; i++) {",
    "    float fi = float(i) / 27.0; float tau = uClk - fi * uLag;",
    "    float tl = uTilt + 0.3 * sin(0.53 * tau) + 0.18 * sin(0.31 * tau + 1.0) + fi * 0.55 * uFan;",
    "    float ct = max(0.25, abs(cos(tl)));",
    "    float rt = 0.7 * sin(0.23 * tau) + 0.35 * sin(0.41 * tau + 2.0) + fi * 0.4 * uFan;",
    "    vec2 q = p - 0.035 * vec2(sin(0.37 * tau), cos(0.29 * tau));",
    "    q = vec2(cos(rt) * q.x - sin(rt) * q.y, sin(rt) * q.x + cos(rt) * q.y);",
    "    vec2 e = vec2(q.x, q.y / ct); float l = max(length(e), 1e-3); float th = atan(e.y, e.x);",
    "    float R = uR * (1.0 - fi * 0.1 * uFan) * (1.0 + 0.06 * sin(2.0 * th + 0.7 * tau) + 0.04 * sin(3.0 * th - 0.5 * tau + 1.0))",
    "      + (uEnv * 0.05 + uKick * 0.035) * sin(4.0 * th - uT * 5.0 + fi * 2.0);",
    // Distance to the tilted ring (an ellipse), corrected by its gradient so the line keeps its width.
    "    vec2 g = vec2(e.x, e.y / ct) / l; float d = (l - R) / max(length(g), 1e-3);",
    "    float w = 0.005 + 0.008 * fi; float line = exp(-d * d / (w * w)); float halo = exp(-abs(d) * 22.0) * 0.08;",
    "    vec3 col = pal(fi); float side = 0.5 + 0.5 * cos(th + 2.3);",
    "    col = mix(col, vec3(1.0, 0.48, 0.14), side * side * (0.25 + 0.6 * uWarm) * fi);",
    "    col = mix(col, vec3(0.66, 0.36, 1.0), uVio * 0.55 * (0.5 + 0.5 * sin(th * 2.0 + tau * 0.3)));",
    "    col = mix(col, vec3(1.0, 0.62, 0.25), uWarm * 0.3);",
    "    acc += col * (line + halo) * (0.35 + 0.65 * pow(1.0 - fi, 1.5)) * (0.72 + 0.28 * sin(th));",
    "  }",
    "  acc *= uBr * 0.42 * (1.0 + uEnv * 0.6 + uKick * 0.5);",
    "  vec3 c = 1.0 - exp(-acc * 1.3); float a = max(c.r, max(c.g, c.b));",
    // Light theme: the same hues as ink, deeper, laid over the page instead of added to it.
    "  if (uLight > 0.5) { float k = clamp(a * 1.1, 0.0, 1.0); gl_FragColor = vec4((c / max(a, 1e-3)) * vec3(0.42, 0.5, 0.82) * k, k); }",
    "  else gl_FragColor = vec4(c, a);",
    "}"
  ].join("\n");

  function compile(gl, type, src) {
    var s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
    return s;
  }

  function Orb(canvas, still) {
    var gl = canvas.getContext("webgl", {alpha: true, antialias: false, premultipliedAlpha: true});
    if (!gl) return null;
    var prog = gl.createProgram();
    gl.attachShader(prog, compile(gl, gl.VERTEX_SHADER, VS));
    gl.attachShader(prog, compile(gl, gl.FRAGMENT_SHADER, FS));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(prog));
    gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    var at = gl.getAttribLocation(prog, "aP");
    gl.enableVertexAttribArray(at);
    gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0);
    var U = {};
    ["uRes", "uT", "uClk", "uLag", "uFan", "uTilt", "uR", "uEnv", "uKick", "uWarm", "uVio", "uBr", "uLight"].forEach(function (n) {
      U[n] = gl.getUniformLocation(prog, n);
    });
    var now = {}, vel = {};
    Object.keys(TARGETS.idle).forEach(function (k) { now[k] = TARGETS.idle[k]; vel[k] = 0; });
    var env = 0, kick = 0, heard = 0, clock = 7, time = 0, last = 0, drawn = "";
    var dpr = Math.min(window.devicePixelRatio || 1, 2);
    function draw(light) {
      var w = Math.max(1, Math.round(canvas.clientWidth * dpr)), h = Math.max(1, Math.round(canvas.clientHeight * dpr));
      if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(U.uRes, canvas.width, canvas.height);
      gl.uniform1f(U.uT, time);
      gl.uniform1f(U.uClk, clock);
      gl.uniform1f(U.uLag, now.lag);
      gl.uniform1f(U.uFan, now.fan + env * 0.5);
      gl.uniform1f(U.uTilt, now.tilt);
      gl.uniform1f(U.uR, now.radius);
      gl.uniform1f(U.uEnv, env);
      gl.uniform1f(U.uKick, kick);
      gl.uniform1f(U.uWarm, now.warm);
      gl.uniform1f(U.uVio, now.violet);
      gl.uniform1f(U.uBr, now.glow);
      gl.uniform1f(U.uLight, light ? 1 : 0);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    }
    return {
      // One step: `state` from orbState, `mic` and `out` as rms (0…1), `light` for the light theme.
      step: function (state, mic, out, stamp, light) {
        var goal = TARGETS[state] || TARGETS.idle;
        if (still) {
          var key = state + (light ? ":light" : ":dark");
          if (key === drawn) return false;
          Object.keys(goal).forEach(function (k) { now[k] = goal[k]; vel[k] = 0; });
          drawn = key;
          draw(light);
          return true;
        }
        if (stamp - last < 32) return false;
        var dt = Math.min(0.05, (stamp - (last || stamp)) / 1000);
        last = stamp;
        time += dt;
        Object.keys(goal).forEach(function (k) {
          var s = spring(now[k], vel[k], goal[k], dt);
          now[k] = s.value; vel[k] = s.velocity;
        });
        // rms of a voice is ≈ 0.01–0.2: a square root makes a quiet voice visible.
        var raw = state === "speaking" ? out : state === "listening" ? mic : 0;
        var level = Math.min(1, Math.sqrt(raw) * 1.6);
        env = envelope(env, level, dt);
        kick = Math.max(kick * Math.exp(-dt / 0.18), Math.max(0, level - heard) * 1.3);
        heard = level;
        clock += dt * now.speed * (1 + env * 0.8);
        draw(light);
        return true;
      }
    };
  }

  // The call's orb is the button holding the model's picture (…/profile/image?…&voice=true) or, while
  // Arc thinks, Open WebUI's spinner in its place.
  function findHost() {
    var picture = document.querySelector('div[style*="voice=true"]');
    return picture ? picture.closest("button") : null;
  }
  var host = null, lens = null, note = null, orb = null, raf = 0, ticker = 0;
  var reduce = window.matchMedia ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
  function still() { return !!(reduce && reduce.matches); }
  function unmount() {
    if (raf) cancelAnimationFrame(raf);
    if (ticker) clearInterval(ticker);
    raf = 0; ticker = 0;
    if (lens && lens.parentElement) lens.parentElement.removeChild(lens);
    if (host) host.classList.remove("earendel-orb-host");
    host = null; lens = null; note = null; orb = null;
  }
  function frame(stamp) {
    raf = 0;
    if (!host || !host.isConnected) { unmount(); callClosed(); return; }
    var voice = (window.__earendelVoice || {}).state || {};
    var spinner = !host.querySelector('div[style*="voice=true"]');
    var light = !(document.documentElement && document.documentElement.classList &&
      document.documentElement.classList.contains("dark"));
    if (orb) orb.step(orbState(spinner, voice), voice.mic || 0, voice.out || 0, stamp, light);
    note.textContent = voice.dead ? t("Il microfono non manda suono: scegli l'ingresso giusto in Impostazioni di Sistema › Suono.")
      : voice.closed ? t("Il microfono si è chiuso: chiudi la conversazione e riaprila per parlare ancora.") : "";
    if (!still() && !document.hidden) raf = requestAnimationFrame(frame);
  }
  function mount(found) {
    unmount();
    host = found;
    host.classList.add("earendel-orb-host");
    lens = document.createElement("div");
    lens.className = "earendel-orb";
    lens.setAttribute("aria-hidden", "true");
    // With the camera on the call shows a small picture at the top (a row 5rem high).
    var row = host.parentElement;
    if (row && row.clientHeight && row.clientHeight < 120) lens.classList.add("earendel-orb-small");
    var canvas = document.createElement("canvas");
    lens.appendChild(canvas);
    note = document.createElement("p");
    note.className = "earendel-orb-note";
    lens.appendChild(note);
    host.appendChild(lens);
    try { orb = Orb(canvas, still()); } catch (e) { orb = null; }
    if (!orb) lens.classList.add("earendel-orb-flat");
    // With Reduce Motion a slow look keeps the still frame's state right; a hidden page draws nothing.
    ticker = setInterval(function () { if (!raf && !document.hidden) frame(performance.now()); }, 250);
    frame(performance.now());
  }
  function look() {
    var found = findHost();
    if (found && found !== host) mount(found);
    else if (!found && host && !host.isConnected) { unmount(); callClosed(); }
  }
  // «Termina»: the call's button left the page, so its microphone stops too (H-030).
  function callClosed() {
    var voice = window.__earendelVoice;
    if (voice && voice.stopAll) voice.stopAll("call_closed");
  }
  var style = document.createElement("style");
  style.textContent = [
    // The ring lies on the window: whatever the button under it paints is cleared.
    ".earendel-orb-host{position:relative;background:transparent !important;box-shadow:none !important;}",
    ".earendel-orb-host>:not(.earendel-orb){visibility:hidden;}",
    ".earendel-orb{position:absolute;left:50%;top:50%;width:13rem;height:13rem;",
    "transform:translate(-50%,-50%);overflow:visible;pointer-events:none;}",
    ".earendel-orb canvas{position:absolute;inset:0;width:100%;height:100%;}",
    ".earendel-orb-small{width:4.5rem;height:4.5rem;}",
    // Without WebGL a plain ring in the orb's blue stands in.
    ".earendel-orb-flat{border-radius:50%;box-shadow:inset 0 0 0 2px rgba(56,140,255,.55);}",
    ".earendel-orb-note{position:absolute;left:50%;top:calc(100% + .75rem);transform:translateX(-50%);width:16rem;",
    "margin:0;font-size:.75rem;line-height:1.3;text-align:center;color:#b45309;}",
    ".earendel-orb-note:empty{display:none;}"
  ].join("");
  var parent = document.head || document.documentElement;
  if (parent && parent.appendChild) parent.appendChild(style);
  if (typeof MutationObserver === "function" && document.documentElement) {
    var pending = false;
    new MutationObserver(function () {
      if (pending) return;
      pending = true;
      setTimeout(function () { pending = false; look(); }, 100);
    }).observe(document.documentElement, {childList: true, subtree: true});
  }
  if (reduce && reduce.addEventListener) reduce.addEventListener("change", function () { if (host) mount(host); });
  if (document.addEventListener) document.addEventListener("visibilitychange", function () { if (host && !raf && !still() && !document.hidden) raf = requestAnimationFrame(frame); });
  window.__earendelOrb = {orbState: orbState, targets: TARGETS, spring: spring, envelope: envelope, look: look,
    mounted: function () { return host; }};
  look();
})();

// The ⓘ under an answer (final27c): Open WebUI 0.11.4 shows the model's usage as it came, in a
// tooltip <pre> (ResponseMessage.svelte): «total_duration: 6103711166», nanoseconds and engine
// names. The tooltip says in words what a person reads there: how long the answer took, the tokens
// read and written, the speed. Both forms are read: the Ollama one (durations in nanoseconds) and
// the OpenAI one (prompt_tokens, completion_tokens). Any other <pre> in a tooltip is left alone.
(function () {
  var t = (typeof window !== "undefined" && window.__earendelText) || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var NS = 1e9;

  function parse(text) {
    var usage = {};
    String(text || "").split("\n").forEach(function (line) {
      var match = /^\s*([\w\/.]+):\s*(-?\d+(?:\.\d+)?)\s*$/.exec(line);
      if (match) usage[match[1]] = parseFloat(match[2]);
    });
    return usage;
  }

  function decimal(value) { return t("{{whole}},{{tenth}}", {whole: value.toFixed(1).split(".")[0], tenth: value.toFixed(1).split(".")[1]}); }
  function known(value) { return typeof value === "number" && isFinite(value); }

  function summary(text) {
    var usage = parse(text);
    var read = known(usage.prompt_eval_count) ? usage.prompt_eval_count : usage.prompt_tokens;
    var written = known(usage.eval_count) ? usage.eval_count : usage.completion_tokens;
    var speed = usage["response_token/s"];
    if (!known(speed) && known(usage.eval_count) && usage.eval_duration > 0) speed = usage.eval_count / (usage.eval_duration / NS);
    var lines = [];
    if (usage.total_duration > 0) lines.push(t("Risposta in {{seconds}} s", {seconds: decimal(usage.total_duration / NS)}));
    var tokens = [];
    if (known(read)) tokens.push(read === 1 ? t("1 letto") : t("{{count}} letti", {count: read}));
    if (known(written)) tokens.push(written === 1 ? t("1 scritto") : t("{{count}} scritti", {count: written}));
    if (tokens.length) lines.push(t("Token: {{list}}", {list: tokens.join(", ")}));
    if (known(speed) && speed > 0) lines.push(t("Velocità: {{speed}} token al secondo", {speed: decimal(speed)}));
    return lines.length ? lines.join("\n") : null;
  }

  function rewrite(root) {
    rewriteAll((root || document).querySelectorAll(".tippy-content pre"));
  }

  function rewriteAll(found) {
    for (var i = 0; i < found.length; i++) {
      var pre = found[i];
      if (pre.getAttribute("data-earendel-usage")) continue;
      var words = summary(pre.textContent);
      if (words === null) continue;
      pre.setAttribute("data-earendel-usage", "true");
      pre.textContent = words;
    }
  }

  // Before the tooltip is painted (the page's watcher hands over each frame's added nodes before the
  // paint): the raw numbers never show. Only the tooltips the frame added are read.
  if (typeof window !== "undefined" && window.__earendelDom) {
    var dom = window.__earendelDom;
    dom.on(function (nodes) { if (nodes.length) rewriteAll(dom.within(nodes, ".tippy-content pre")); });
  } else if (typeof MutationObserver === "function" && document.documentElement) {
    new MutationObserver(function () { rewrite(document); }).observe(document.documentElement, {childList: true, subtree: true});
  } else {
    setInterval(function () { rewrite(document); }, 500);
  }
  window.__earendelUsage = {summary: summary, rewrite: rewrite};
})();

// Cloud project consent before sending. The host resolves the model (including the native chip),
// project and persistent consent again at admission. This page never stores a grant.
(function () {
  if (typeof window.fetch !== "function" || typeof Request === "undefined" || typeof Response === "undefined") return;
  var t = window.__earendelText || function (text, values) { return text.replace(/\{\{(\w+)\}\}/g, function (m, k) { return values && k in values ? String(values[k]) : m; }); };
  var original = window.fetch;
  var panel, notice, choice, checkbox, yes, no, approved = null;
  var selectorChoice = null;
  var previewKey = "", previewVersion = 0, shown = null, renderedFields = null, sendGesture = null, waiting = null;

  // Before consent, Open WebUI has already appended two browser-only nodes. Its ordinary
  // error handler retains them. Record only our own denied submission, never a server 409.
  var cancelledTurns = new Map();
  window.__earendelRollbackCloudCancel = function (chatId, replyId, history) {
    var turn = cancelledTurns.get(replyId);
    if (!turn || turn.chat !== chatId) return false;
    cancelledTurns.delete(replyId);
    var nodes = history && history.messages;
    var reply = nodes && nodes[replyId], user = nodes && nodes[turn.user];
    var parent = nodes && nodes[turn.parent];
    if (!reply || !user || reply.role !== "assistant" || user.role !== "user" ||
        reply.parentId !== user.id || user.parentId !== turn.parent ||
        !Array.isArray(reply.childrenIds) || reply.childrenIds.length ||
        !Array.isArray(user.childrenIds) || user.childrenIds.length !== 1 || user.childrenIds[0] !== replyId ||
        (turn.parent !== null && (!parent || !Array.isArray(parent.childrenIds) || !parent.childrenIds.includes(user.id)))) return false;
    if (parent) parent.childrenIds = parent.childrenIds.filter(function (id) { return id !== user.id; });
    if (history.currentId === replyId || history.currentId === user.id) history.currentId = turn.parent;
    delete nodes[replyId];
    delete nodes[user.id];
    return true;
  };

  function chat() {
    var m = /^\/c\/([A-Za-z0-9-]{1,64})(?:\/|$)/.exec(location.pathname);
    return m ? m[1] : "";
  }
  // The model the selector shows (the reasoning section reads it): on a new chat Open WebUI has
  // removed sessionStorage.selectedModels, so the key alone names no model there.
  function selected() {
    var shown = typeof window.__earendelSelectedModel === "function" ? window.__earendelSelectedModel() : "";
    if (shown) return shown;
    try { return JSON.parse(sessionStorage.getItem("selectedModels") || "[]")[0] || ""; }
    catch (e) { return ""; }
  }
  function references(text) { return /(?:^|[\s(\[{"'])@[^\s]/.test(text); }
  function draft() {
    var input = document.getElementById("chat-input");
    var text = input ? (input.value || input.innerText || input.textContent || "") : "";
    return {chat_id: chat(), model: selected(), project_mode: false, text:text, has_files:references(text)};
  }
  function mount() {
    var composer = document.getElementById("message-input-container");
    if (!composer) return false;
    if (!panel) {
      panel = document.createElement("section");
      panel.id = "earendel-cloud-project-notice";
      panel.hidden = true;
      panel.style.cssText = "padding:.5rem .75rem;line-height:1.4;font-size:.875rem;overflow-wrap:anywhere";
      notice = document.createElement("p");
      notice.setAttribute("role", "status");
      panel.appendChild(notice);
      choice = document.createElement("label");
      checkbox = document.createElement("input");
      checkbox.type = "checkbox";
      var choiceText = document.createElement("span");
      choiceText.textContent = t("Autorizzo solo questo lavoro");
      choiceText.style.cssText = "margin-inline-start:.35rem";
      choice.appendChild(checkbox);
      choice.appendChild(choiceText);
      panel.appendChild(choice);
      checkbox.addEventListener("change", function (event) {
        approved = event.isTrusted && checkbox.checked ? shown : null;
      });
      yes = document.createElement("button");
      no = document.createElement("button");
      [yes, no].forEach(function (b) {
        b.type = "button";
        b.hidden = true;
        b.style.cssText = "margin:.4rem .5rem 0 0;padding:.3rem .65rem;border:1px solid currentColor;border-radius:.45rem";
        panel.appendChild(b);
      });
      yes.textContent = t("Conferma e invia");
      no.textContent = t("Annulla");
      yes.addEventListener("click", function (e) { e.preventDefault(); if (e.isTrusted && waiting) waiting.finish(true); });
      no.addEventListener("click", function (e) { e.preventDefault(); if (waiting) waiting.finish(false); });
    }
    if (panel.parentElement !== composer) composer.insertBefore(panel, composer.firstChild);
    return true;
  }
  function display(text, confirm, allowChoice) {
    if (!mount()) return false;
    if (notice.textContent !== text) notice.textContent = text;
    approved = null;
    checkbox.checked = false;
    choice.hidden = !allowChoice;
    yes.hidden = no.hidden = !confirm;
    panel.hidden = !text;
    return true;
  }
  function description(view) {
    if (view.mode === "local" || view.mode === "handover") return "";
    var values = {provider: view.provider, model: view.model.replace(/^cloud\/[^/]+\//, ""), path: view.path};
    if (view.mode === "chat") return t("Questa richiesta va a {{model}} ({{provider}}).", values);
    if (view.mode === "new") return t("Con Invia autorizzi {{model}} ({{provider}}) a ricevere la richiesta e i file che produrrà, solo per questo lavoro.", values);
    if (view.mode === "existing") return view.path
      ? t("Per questo lavoro, {{model}} ({{provider}}) potrà ricevere la richiesta e i file del progetto {{path}}. È richiesta la tua conferma.", values)
      : t("Per questo lavoro, {{model}} ({{provider}}) potrà ricevere la richiesta e gli allegati. Prima dell’invio potrai verificare il percorso e confermare.", values);
    if (view.mode === "persistent") return t("Il progetto {{path}} consente già a {{model}} ({{provider}}) di ricevere la richiesta e i file del lavoro.", values);
    return "";
  }
  function failed(text, status) {
    return new Response(JSON.stringify({detail:text}), {status:status || 409, headers:{"Content-Type":"application/json"}});
  }
  async function ask(fields, action, signal) {
    var headers = {"Content-Type":"application/json"};
    var token = localStorage.getItem("token");
    if (token) headers.Authorization = "Bearer " + token;
    var response = await original.call(window, "/earendel/cloud/project-turn", {
      method:"POST", headers:headers, credentials:"same-origin", signal:signal,
      body:JSON.stringify(Object.assign({}, fields, {action:action, supports_local_handover:true}))
    });
    var data = await response.json();
    if (!response.ok) {
      var failure = new Error(data && typeof data.detail === "string" ? data.detail : t("Impossibile verificare il permesso per il lavoro cloud."));
      failure.status = response.status;
      throw failure;
    }
    if (action !== "cancel" && (!data || !["local","handover","chat","new","existing","persistent"].includes(data.mode) ||
        (data.mode !== "local" && (typeof data.model !== "string" || !data.model.startsWith("cloud/") || !data.provider)))) {
      throw new Error(t("Impossibile verificare il permesso per il lavoro cloud."));
    }
    return data;
  }
  function refresh(force) {
    if (!mount()) return;
    if (waiting) {
      if (!waiting.current()) waiting.finish(false);
      return;
    }
    var fields = draft();
    var key = JSON.stringify(fields);
    if (!force && key === previewKey) return;
    previewKey = key;
    var version = ++previewVersion;
    // Keep the text steady while rechecking edits. Invalidate the previous consent immediately.
    var previous = renderedFields;
    shown = null;
    approved = null;
    checkbox.checked = false;
    choice.hidden = true;
    if (!fields.text.trim() || !localStorage.getItem("token") || !previous ||
        previous.chat_id !== fields.chat_id || previous.model !== fields.model ||
        previous.project_mode !== fields.project_mode) {
      display("", false);
      renderedFields = null;
    }
    if (!fields.text.trim() || !localStorage.getItem("token")) return;
    return ask(fields, "preview").then(function (view) {
      if (version !== previewVersion || waiting || key !== JSON.stringify(draft())) return;
      var text = description(view);
      renderedFields = fields;
      if (display(text, false, view.mode === "existing" && !!view.path) && text) shown = {fields:fields, view:view};
    }).catch(function (e) {
      if (version === previewVersion && !waiting) display(e.message, false);
    });
  }
  // Capture the notice actually on screen at the person's Send. A programmatic send or a changed
  // destination needs its own confirmation. Open WebUI may clear the editor before calling fetch.
  function capture(event) {
    if (!event.isTrusted) return;
    if (waiting && event.type === "keydown" && event.key === "Escape") {
      event.preventDefault();
      waiting.finish(false);
      return;
    }
    var target = event.target;
    if (!target || !target.closest) return;
    var send = event.type === "click" ? target.closest("#send-message-button") :
      event.key === "Enter" && !event.shiftKey && !event.isComposing && target.closest("#chat-input");
    if (send) {
      var fields = draft();
      var informed = selectorChoice && !selectorChoice.used && selectorChoice.chat === fields.chat_id ? selectorChoice : null;
      if (informed) informed.used = true;
      var visible = shown && panel && !panel.hidden ? shown : null;
      sendGesture = (visible || informed) ? {shown:visible, native:informed, fields:fields, confirmed:!!visible && approved === visible, at:Date.now()} : null;
      approved = null;
      if (checkbox) checkbox.checked = false;
    }
  }
  document.addEventListener("click", capture, true);
  document.addEventListener("keydown", capture, true);
  function confirmView(view, signal) {
    return new Promise(function (resolve) {
      if (waiting || signal.aborted || !display(description(view), true)) return resolve(false);
      var snapshot = JSON.stringify(draft());
      function current() { return JSON.stringify(draft()) === snapshot; }
      var abort = function () { finish(false); };
      function finish(value) {
        if (!waiting || waiting.finish !== finish) return;
        waiting = null;
        signal.removeEventListener("abort", abort);
        display("", false);
        resolve(value && current());
      }
      waiting = {finish:finish, current:current};
      signal.addEventListener("abort", abort, {once:true});
      no.focus();
    });
  }
  function sameScope(fields, view, gesture) {
    if (!gesture || !gesture.shown || Date.now() - gesture.at > 30000) return false;
    var prior = gesture.shown;
    // The host allocates the fresh chat ID between Send and the first completion in some clients.
    var sameChat = prior.fields.chat_id === fields.chat_id || (!prior.fields.chat_id && fields.parent_id === null);
    return sameChat && prior.fields.text.trim() === fields.text.trim() && prior.fields.project_mode === fields.project_mode &&
      prior.view.mode === view.mode && prior.view.model === view.model && prior.view.provider === view.provider &&
      (view.mode === "new" || prior.view.path === view.path);
  }
  function content(value) {
    return typeof value === "string" ? value : Array.isArray(value) ? value.filter(function (p) {
      return p && typeof p.text === "string";
    }).map(function (p) { return p.text; }).join("\n") : "";
  }
  async function complete(self, input, init, request, gesture) {
    var grant;
    function report(text) {
      if (chat() === screen && !waiting) {
        ++previewVersion;
        shown = null;
        display(text, false);
      }
    }
    var screen = chat();
    try {
      var body = await request.json();
      var messages = Array.isArray(body.messages) ? body.messages : [];
      var user = body.user_message || messages.slice().reverse().find(function (m) { return m && m.role === "user"; }) || {};
      function inputs(message) {
        return message && (["files","file_ids","images","attachments"].some(function (key) {
          var value = message[key];
          if (value == null) return false;
          if (typeof value === "object") return Object.keys(value).length > 0;
          return typeof value !== "string" || value.length > 0;
        }) || (Array.isArray(message.content) && message.content.some(function (part) {
          return !part || !["text","input_text","output_text"].includes(part.type);
        })) || ((!message.role || message.role === "user") && references(content(message.content))));
      }
      var fields = {chat_id:body.chat_id || "", message_id:body.assistant_message_id || body.id || "", model:body.model || "",
        parent_id:Object.prototype.hasOwnProperty.call(user, "parentId") ? user.parentId : body.parent_id, project_mode:request.headers.get("X-Earendel-Project") === "1",
        text:content(typeof user === "string" ? user : user.content),
        current_inputs:!!(inputs(body) || inputs(user)), has_files:!!(inputs(body) || inputs(body.metadata) || inputs(user) || messages.some(inputs))};
      var informed = gesture && gesture.native;
      var first = informed && !informed.chat && fields.parent_id === null && Date.now() - gesture.at <= 30000 &&
        gesture.fields.text.trim() === fields.text.trim() && gesture.fields.project_mode === fields.project_mode;
      function sameScreen() { return chat() === screen || (first && !screen && chat() === fields.chat_id); }
      var view = await ask(fields, "preview", request.signal);
      // The window moves its saved selection from the draft to the new chat asynchronously.
      // Wait only for this informed root turn and always verify the definitive account/chat choice.
      for (var attempt = 0; first && fields.chat_id && view.mode === "local" && attempt < 8; attempt++) {
        if (request.signal.aborted || !sameScreen() || selectorChoice !== informed) throw new Error(t("Invio cloud annullato."));
        await new Promise(function (resolve) { setTimeout(resolve, 125); });
        view = await ask(fields, "preview", request.signal);
      }
      if (view.mode === "local" && ((gesture && (gesture.shown || informed)) || fields.model.startsWith("cloud/"))) {
        throw new Error(t("La scelta del modello cloud è cambiata. Controlla il modello e invia di nuovo."));
      }
      if (view.mode === "chat" && gesture && (informed ? informed.model !== view.model : gesture.shown.view.model !== view.model)) {
        throw new Error(t("La scelta del modello cloud è cambiata. Controlla il modello e invia di nuovo."));
      }
      if (view.mode === "new" || view.mode === "existing" || view.mode === "persistent") {
        if (!sameScreen() || request.signal.aborted) throw new Error(t("Invio cloud annullato."));
        var matches = sameScope(fields, view, gesture) || !!(first && view.mode === "new" && !fields.has_files && view.model === informed.model && selectorChoice === informed);
        var confirmed = !!(view.mode === "existing" && matches && gesture.confirmed);
        if (!confirmed && (view.mode === "existing" || (!matches && (view.mode === "new" || gesture)))) {
          confirmed = await confirmView(view, request.signal);
          if (!confirmed) {
            if (fields.chat_id && fields.message_id && user.id && fields.parent_id !== undefined &&
                !body.assistant_message_id && !body.regeneration_prompt) {
              cancelledTurns.set(fields.message_id, {chat:fields.chat_id, user:user.id, parent:fields.parent_id});
              if (cancelledTurns.size > 32) cancelledTurns.delete(cancelledTurns.keys().next().value);
            }
            throw new Error(t("Invio cloud annullato."));
          }
        }
        var permit = await ask(Object.assign({}, fields, {expected_model:view.model, expected_mode:view.mode,
          path:view.path || "", confirmed:confirmed}), "authorize", request.signal);
        grant = permit.token;
        if (permit.mode !== view.mode || permit.model !== view.model || typeof grant !== "string" || !grant || permit.path !== view.path) {
          throw new Error(t("Impossibile verificare il permesso per il lavoro cloud."));
        }
      }
      if (request.signal.aborted || !sameScreen()) throw new Error(t("Invio cloud annullato."));
      var headers = new Headers(request.headers);
      headers.delete("X-Earendel-Local-Handover");
      if (view.mode === "handover") headers.set("X-Earendel-Local-Handover", "1");
      headers.delete("X-Earendel-Project-Grant");
      headers.delete("X-Earendel-Expected-Cloud-Model");
      if (typeof view.model === "string" && view.model.startsWith("cloud/")) headers.set("X-Earendel-Expected-Cloud-Model", view.model);
      if (grant) headers.set("X-Earendel-Project-Grant", grant);
      var response = await original.call(self, input, Object.assign({}, init, {headers:headers}));
      if (!response.ok && headers.has("X-Earendel-Expected-Cloud-Model")) {
        var problem = await response.clone().json().catch(function () { return {}; });
        report(typeof problem.detail === "string" ? problem.detail : t("La richiesta cloud non è stata completata."));
      }
      return response;
    } catch (e) {
      if (grant) ask({token:grant}, "cancel").catch(function () {});
      var message = e.message || t("Impossibile verificare il permesso per il lavoro cloud.");
      report(message);
      return failed(message, e.status);
    }
  }
  window.fetch = function (input, init) {
    var url = new URL(input instanceof Request ? input.url : input, location.href);
    var method = String((init && init.method) || (input instanceof Request ? input.method : "GET")).toUpperCase();
    if (url.origin !== location.origin || url.pathname !== "/api/chat/completions" || method !== "POST") return original.apply(this, arguments);
    var gesture = sendGesture;
    sendGesture = null;
    var request = new Request(input instanceof Request ? input.clone() : url, init);
    return complete(this, input, init, request, gesture);
  };
  window.__earendelWebCloudSelected = function (model) { return window.__earendelCloudSelected(model, chat()); };
  window.__earendelCloudSelected = function (model, selectedChat) {
    selectorChoice = typeof model === "string" && model.startsWith("cloud/") ? {model:model, chat:selectedChat} : null;
    return window.__earendelCloudProjectRefresh();
  };
  window.__earendelCloudProjectRefresh = function () {
    if (waiting) waiting.finish(false);
    sendGesture = null;
    return refresh(true);
  };
  setInterval(function () { refresh(false); }, 500);
  refresh(false);
})();
