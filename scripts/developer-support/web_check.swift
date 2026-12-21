// Host-owned browser for check_web: opens one local page in the system WebKit, off screen, with
// every request outside the page's own origin blocked, runs scripted steps the way a person
// would (click a control by its accessible name, type into a field, press a key) and reports
// what the page showed, its console errors and a screenshot.
//
//   web_check request.json > result.json      (or the request on standard input)
//
// request: {"url": "http://127.0.0.1:PORT/", "steps": [{"action": "click|type|press|hold|drag|wait|wait_for|reload",
//           "target": "accessible name", "text": "...", "seconds": 1}], "screenshot": "/path.png",
//           "width": 1024, "height": 768, "timeout": 20}
// The page runs a second after load and a moment after each step, with its animation frames;
// each step row carries the page text after it (page_text), the result the text before any step
// (text_before), the frames rendered (frames) and what each canvas draws (drawing, and seen: the
// same facts in words). The window is transparent, ignores the mouse and
// keeps one pixel on screen; the app never activates: no Dock icon, no focus.
import AppKit
import CryptoKit
import IOKit.pwr_mgt
import Network
import WebKit

func fail(_ message: String) -> Never {
    FileHandle.standardError.write((message + "\n").data(using: .utf8)!)
    exit(2)
}

let MAX_TEXT = 8000
let OBSERVE_AFTER_LOAD: TimeInterval = 1.0
let OBSERVE_AFTER_STEP: TimeInterval = 0.3
let MAX_CONSOLE = 20

// The page's console, its uncaught errors and failed resource loads, posted to the host. Installed
// before any page script runs; the hooks live in the page world so they see what the page logs.
let consoleHook = """
(() => {
  // Frames with the display off or the screen locked (WebKit then runs none, measured): every
  // animation-frame callback also gets a timer, and whichever comes first runs it once. With the
  // display on, native frames win as before; hidden, the page's code still runs frame by frame.
  const nativeRAF = window.requestAnimationFrame.bind(window), nativeCAF = window.cancelAnimationFrame.bind(window);
  const pending = new Map(); let seq = 0;
  window.requestAnimationFrame = (callback) => {
    const id = ++seq; let done = false;
    const run = (time, timer) => { if (done) return; done = true; const p = pending.get(id); pending.delete(id);
      if (p) { if (timer) nativeCAF(p[0]); else clearTimeout(p[1]); }
      callback(time); };
    pending.set(id, [nativeRAF((t) => run(t, false)), setTimeout(() => run(performance.now(), true), 40), run]);
    return id;
  };
  // Hidden pages get slow timers: the helper also sends a tick every ~25 ms, which runs the waiting
  // callbacks as one frame.
  window.addEventListener('earendel-tick', () => { const now = performance.now(); for (const p of Array.from(pending.values())) p[2](now, true); });
  window.cancelAnimationFrame = (id) => { const p = pending.get(id); if (p) { nativeCAF(p[0]); clearTimeout(p[1]); pending.delete(id); } };
  const post = (kind, text) => { try { window.webkit.messageHandlers.earendel.postMessage({kind, text: String(text).slice(0, 500)}); } catch (_) {} };
  const show = (v) => { try { return typeof v === 'string' ? v : (v instanceof Error ? (v.name + ': ' + v.message) : JSON.stringify(v)); } catch (_) { return String(v); } };
  const fetchPage = window.fetch;
  window.fetch = async function(input, options) {
    const target = input instanceof Request ? input.url : String(input);
    try {
      const response = await fetchPage.call(this, input, options);
      if (response.status >= 400) post('resource', response.status + ' ' + target);
      return response;
    } catch (error) { post('resource', target + ': ' + show(error)); throw error; }
  };
  const xhrOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function(...args) {
    const result = xhrOpen.apply(this, args);
    this.addEventListener('loadend', () => {
      if (!this.status || this.status >= 400) post('resource', this.status + ' ' + args[1]);
    }, {once: true});
    return result;
  };
  const original = console.error.bind(console);
  console.error = (...args) => { post('console', args.map(show).join(' ')); original(...args); };
  // WebGPU reports asynchronous validation failures on the device, not on window.
  // Listen before the page receives each device. Leave its handlers and error scopes alone.
  const adapter = window.GPUAdapter?.prototype;
  if (adapter?.requestDevice) {
    const request = adapter.requestDevice, seen = new Set();
    adapter.requestDevice = function(...args) {
      return request.apply(this, args).then(device => {
        device.addEventListener('uncapturederror', event => {
          if (!event.isTrusted || !event.error || seen.size >= 3) return;
          const text = (event.error.constructor.name + ': ' + event.error.message).slice(0, 500);
          if (!seen.has(text)) { seen.add(text); post('webgpu', text); }
        });
        return device;
      });
    };
  }
  window.addEventListener('error', (e) => {
    if (e.target && e.target !== window && (e.target.src || e.target.href)) { post('resource', 'failed to load ' + (e.target.src || e.target.href)); return; }
    post('exception', (e.message || 'error') + (e.lineno ? ' (line ' + e.lineno + ')' : ''));
  }, true);
  window.addEventListener('unhandledrejection', (e) => post('rejection', show(e.reason)));
  // A link or form to another origin never starts: WebKit opens the connection of a navigation
  // before its policy can cancel it (measured), so it is stopped here, in the page.
  const outside = (url) => { try { return new URL(url, location.href).origin !== location.origin; } catch (_) { return true; } };
  window.addEventListener('click', (e) => {
    const link = e.target && e.target.closest && e.target.closest('a[href],area[href]');
    if (link && outside(link.href)) { e.preventDefault(); post('blocked', link.href); }
  }, true);
  window.addEventListener('submit', (e) => {
    const action = (e.submitter && e.submitter.formAction) || e.target.action;
    if (action && outside(action)) { e.preventDefault(); post('blocked', action); }
  }, true);
  // What each canvas draws (2026-11-26): a model with no vision model loaded cannot look at the
  // screenshot, so the check counts the 2D drawing calls and where they land in canvas pixels after
  // the current transform. A scene scaled past its canvas (ctx.scale(2,2) on an 800x500 world in
  // an 800x500 canvas: a quarter of a football pitch) then shows as calls and bounds beyond the edge.
  const drawn = new WeakMap();
  const stat = (canvas) => { let s = drawn.get(canvas); if (!s) { s = {kind: '2d', calls: 0, outside: 0, x0: Infinity, y0: Infinity, x1: -Infinity, y1: -Infinity}; drawn.set(canvas, s); } return s; };
  const mark = (ctx, points, plain) => {
    const canvas = ctx.canvas;
    if (!canvas || !points.length) return;
    const m = plain ? {a: 1, b: 0, c: 0, d: 1, e: 0, f: 0} : ctx.getTransform();
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const [px, py] of points) {
      const x = m.a * px + m.c * py + m.e, y = m.b * px + m.d * py + m.f;
      if (!Number.isFinite(x) || !Number.isFinite(y)) return;
      x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y);
    }
    const s = stat(canvas);
    s.calls++;
    if (x1 < 0 || y1 < 0 || x0 > canvas.width || y0 > canvas.height) s.outside++;
    s.x0 = Math.min(s.x0, x0); s.y0 = Math.min(s.y0, y0); s.x1 = Math.max(s.x1, x1); s.y1 = Math.max(s.y1, y1);
  };
  const box = (x, y, w, h) => [[x, y], [x + w, y], [x, y + h], [x + w, y + h]];
  const num = (v) => Number(v) || 0;
  const proto = window.CanvasRenderingContext2D && window.CanvasRenderingContext2D.prototype;
  const wrap = (name, points, plain) => {
    const original = proto && proto[name];
    if (typeof original !== 'function') return;
    proto[name] = function (...a) { try { mark(this, points(a), plain); } catch (_) {} return original.apply(this, a); };
  };
  for (const name of ['fillRect', 'strokeRect', 'rect', 'roundRect']) wrap(name, (a) => box(num(a[0]), num(a[1]), num(a[2]), num(a[3])));
  for (const name of ['fillText', 'strokeText']) wrap(name, (a) => [[num(a[1]), num(a[2])]]);
  for (const name of ['moveTo', 'lineTo']) wrap(name, (a) => [[num(a[0]), num(a[1])]]);
  wrap('quadraticCurveTo', (a) => [[num(a[2]), num(a[3])]]);
  wrap('bezierCurveTo', (a) => [[num(a[4]), num(a[5])]]);
  wrap('arcTo', (a) => [[num(a[2]), num(a[3])]]);
  wrap('arc', (a) => box(num(a[0]) - num(a[2]), num(a[1]) - num(a[2]), 2 * num(a[2]), 2 * num(a[2])));
  wrap('ellipse', (a) => box(num(a[0]) - num(a[2]), num(a[1]) - num(a[3]), 2 * num(a[2]), 2 * num(a[3])));
  wrap('drawImage', (a) => a.length >= 9 ? box(num(a[5]), num(a[6]), num(a[7]), num(a[8]))
    : a.length >= 5 ? box(num(a[1]), num(a[2]), num(a[3]), num(a[4]))
    : box(num(a[1]), num(a[2]), num(a[0] && (a[0].videoWidth || a[0].naturalWidth || a[0].width)), num(a[0] && (a[0].videoHeight || a[0].naturalHeight || a[0].height))));
  wrap('putImageData', (a) => box(num(a[1]), num(a[2]), num(a[0] && a[0].width), num(a[0] && a[0].height)), true);
  const getContext = window.HTMLCanvasElement && window.HTMLCanvasElement.prototype.getContext;
  if (getContext) window.HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
    const context = getContext.call(this, kind, ...rest);
    try { if (context) stat(this).kind = String(kind).toLowerCase(); } catch (_) {}
    return context;
  };
  // The host's content world asks with this event and reads the answer from the attribute (the two
  // worlds share the document, not their objects).
  window.addEventListener('earendel-drawing', () => {
    const rows = Array.from(document.querySelectorAll('canvas')).map((canvas) => {
      const s = drawn.get(canvas);
      return s ? {kind: s.kind, calls: s.calls, outside: s.outside, bounds: s.calls ? [s.x0, s.y0, s.x1, s.y1] : null} : null;
    });
    document.documentElement.setAttribute('data-earendel-drawing', JSON.stringify(rows));
  });
})();
"""

// One step, run in the host's own content world (the page cannot replace these functions).
let stepScript = """
const norm = (t) => String(t || '').replace(/\\s+/g, ' ').trim();
const low = (t) => norm(t).toLocaleLowerCase();
const visible = (el) => {
  if (!el.isConnected || el.closest('[hidden],[aria-hidden="true"]')) return false;
  const style = getComputedStyle(el);
  return style.visibility !== 'hidden' && style.display !== 'none' && el.getClientRects().length > 0;
};
const textOf = (el) => norm(el.innerText || el.textContent);
const nameOf = (el) => {
  const by = el.getAttribute('aria-labelledby');
  if (by) { const t = by.split(/\\s+/).map(id => document.getElementById(id)).filter(Boolean).map(textOf).join(' '); if (t) return t; }
  if (el.getAttribute('aria-label')) return norm(el.getAttribute('aria-label'));
  const tag = el.tagName.toLowerCase();
  if (tag === 'input' || tag === 'textarea' || tag === 'select') {
    const type = (el.getAttribute('type') || '').toLowerCase();
    if (['button', 'submit', 'reset'].includes(type)) return norm(el.value || (type === 'submit' ? 'Submit' : type === 'reset' ? 'Reset' : ''));
    if (type === 'image') return norm(el.alt);
    if (el.labels && el.labels.length) return norm(Array.from(el.labels).map(textOf).join(' '));
    return norm(el.getAttribute('placeholder') || el.title);
  }
  if (tag === 'img') return norm(el.alt);
  return textOf(el) || norm(el.title);
};
const CLICKABLE = 'button,a[href],summary,label,[role=button],[role=link],[role=checkbox],[role=radio],[role=tab],[role=menuitem],[role=switch],[role=option],input[type=button],input[type=submit],input[type=reset],input[type=checkbox],input[type=radio],input[type=image]';
const FIELDS = 'input:not([type=button]):not([type=submit]):not([type=reset]):not([type=checkbox]):not([type=radio]):not([type=hidden]):not([type=image]),textarea,select,[contenteditable=""],[contenteditable=true],[role=textbox],[role=searchbox],[role=combobox]';
const roleOf = (el) => el.getAttribute('role') || ({a: 'link', button: 'button', summary: 'button', select: 'combobox', textarea: 'textbox', label: 'label'})[el.tagName.toLowerCase()]
  || (el.tagName.toLowerCase() === 'input' ? ({button: 'button', submit: 'button', reset: 'button', checkbox: 'checkbox', radio: 'radio', image: 'button'})[(el.type || '').toLowerCase()] || 'textbox' : 'textbox');
const controls = () => Array.from(document.querySelectorAll(CLICKABLE + ',' + FIELDS)).filter(visible)
  .map(el => ({role: roleOf(el), name: nameOf(el).slice(0, 80)})).filter(c => c.role !== 'label').slice(0, 40);
const find = (selector, target) => {
  const all = Array.from(document.querySelectorAll(selector)).filter(visible);
  const want = low(target);
  const exact = all.filter(el => low(nameOf(el)) === want);
  if (exact.length) return {el: exact[0]};
  const part = all.filter(el => want && low(nameOf(el)).includes(want));
  if (part.length === 1) return {el: part[0]};
  if (part.length > 1) return {error: 'ambiguous', detail: part.slice(0, 6).map(nameOf).join(' | ')};
  return {error: 'not_found', detail: all.slice(0, 12).map(nameOf).filter(Boolean).join(' | ')};
};
const settle = (afterDrag = false) => new Promise(done => {
  const started = performance.now();
  let last = started, rendered = false;
  const watcher = new MutationObserver(records => {
    last = performance.now();
    if (afterDrag && records.some(record => record.type !== 'attributes')) rendered = true;
  });
  watcher.observe(document, {subtree: true, childList: true, attributes: true, characterData: true});
  const tick = () => {
    const now = performance.now(), elapsed = now - started;
    // A hidden WebKit page can coalesce a 50 ms interval to one second.
    // A late first poll alone cannot establish that the caption caught up.
    const ready = !afterDrag || rendered || elapsed >= 1050;
    if ((ready && now - last >= 150) || elapsed >= 2000) { watcher.disconnect(); done(); return; }
    if (afterDrag) frame().then(tick); else setTimeout(tick, 50);
  };
  if (afterDrag) frame().then(tick); else setTimeout(tick, 100);
});
// Pointer and mouse events at a point, as a mouse sends them: pages listen for either.
const pointAt = (el, type, x, y, buttons) => {
  const init = {bubbles: true, cancelable: true, composed: true, view: window, button: 0, buttons, clientX: x, clientY: y,
                screenX: x, screenY: y, pointerId: 1, pointerType: 'mouse', isPrimary: true};
  el.dispatchEvent(type.startsWith('pointer') ? new PointerEvent(type, init) : new MouseEvent(type, init));
};
const centre = (el) => { const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; };
const mouse = (el, type) => { const [x, y] = centre(el); pointAt(el, type, x, y, type.endsWith('down') ? 1 : 0); };
// The page's own drawing when a step names no control: its largest canvas or SVG, else the body.
const surface = () => {
  const all = Array.from(document.querySelectorAll('canvas,svg')).filter(visible)
    .map(el => [el, el.getBoundingClientRect()]).filter(([, r]) => r.width * r.height > 0)
    .sort((a, b) => b[1].width * b[1].height - a[1].width * a[1].height);
  return all.length ? all[0][0] : document.body;
};
// Drag runs in the isolated client world. The page's hidden-frame shim does
// not apply here, so use the host tick if WebKit stops rendering frames.
const frame = () => new Promise(done => {
  const started = performance.now();
  const finish = () => {
    window.removeEventListener('earendel-tick', tick);
    cancelAnimationFrame(id);
    done();
  };
  const tick = () => { if (performance.now() - started >= 40) finish(); };
  const id = requestAnimationFrame(finish);
  window.addEventListener('earendel-tick', tick);
});
const sleep = (ms) => new Promise(done => setTimeout(done, ms));
// Key names as KeyboardEvent.key, with the legacy keyCode many pages still read.
const CODES = {Enter: 13, Tab: 9, Escape: 27, ' ': 32, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Backspace: 8,
               Shift: 16, Control: 17, Alt: 18, PageUp: 33, PageDown: 34, End: 35, Home: 36, '+': 187, '=': 187, '-': 189, ',': 188, '.': 190};
const KEYS = ['Enter', 'Tab', 'Escape', 'Space', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Backspace', 'Shift', 'Control',
              'Alt', 'PageUp', 'PageDown', 'Home', 'End'];
const keyName = (name) => name === 'Space' ? ' ' : name;
const validKey = (name) => KEYS.includes(name) || (name.length === 1 && '+-=,.'.concat('abcdefghijklmnopqrstuvwxyz0123456789').includes(name.toLowerCase()));
const keyEvent = (el, type, name, repeat) => {
  const lower = name.toLowerCase();
  const code = name === ' ' ? 'Space' : /^[a-z]$/.test(lower) ? 'Key' + lower.toUpperCase() : /^[0-9]$/.test(name) ? 'Digit' + name : name;
  const keyCode = CODES[name] || (name.length === 1 ? name.toUpperCase().charCodeAt(0) : 0);
  // keyCode, which and charCode go in the init: a property defined here would live only in the
  // host's content world, and the page's handlers would still read 0 (measured).
  const legacy = type === 'keypress' ? name.charCodeAt(0) : keyCode;
  el.dispatchEvent(new KeyboardEvent(type, {key: name, code, repeat, bubbles: true, cancelable: true, composed: true, view: window,
                                            shiftKey: name === 'Shift', ctrlKey: name === 'Control', altKey: name === 'Alt',
                                            keyCode: legacy, which: legacy, charCode: type === 'keypress' ? legacy : 0}));
};
const key = (el, name) => {
  for (const type of ['keydown', 'keypress', 'keyup']) {
    if (type === 'keypress' && name.length !== 1 && name !== 'Enter') continue;
    keyEvent(el, type, name, false);
  }
};
// What the page shows now, for the step's row: the checker compares rows, not only the last page.
const shown = () => norm(document.body ? document.body.innerText : '').slice(0, 600);
// What the page draws, as facts in words: each canvas's size, how much of it is one flat colour,
// where the paint that differs lies, where its drawing calls landed, and what is outside the window.
const drawing = () => {
  window.dispatchEvent(new Event('earendel-drawing'));
  let hooked = [];
  try { hooked = JSON.parse(document.documentElement.getAttribute('data-earendel-drawing') || '[]'); } catch (_) {}
  document.documentElement.removeAttribute('data-earendel-drawing');
  const vw = window.innerWidth, vh = window.innerHeight, seen = [];
  const rows = Array.from(document.querySelectorAll('canvas')).slice(0, 6).map((canvas, index) => {
    const r = canvas.getBoundingClientRect(), h = hooked[index] || null;
    const name = 'canvas ' + (index + 1) + (canvas.id ? ' #' + canvas.id : '') + ' (' + canvas.width + 'x' + canvas.height + ')';
    const row = {canvas: index + 1, id: canvas.id || '', size: [canvas.width, canvas.height],
                 shown: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)], context: h ? h.kind : 'none'};
    const inside = Math.max(0, Math.min(r.right, vw) - Math.max(r.left, 0)) * Math.max(0, Math.min(r.bottom, vh) - Math.max(r.top, 0));
    row.in_window = r.width * r.height > 0 ? Math.round(100 * inside / (r.width * r.height)) / 100 : 0;
    if (!visible(canvas) || r.width * r.height === 0) seen.push(name + ' is not shown on the page (hidden or zero size)');
    else if (row.in_window < 0.98) seen.push(name + ': ' + Math.round(100 * (1 - row.in_window)) + '% of it is outside the ' + vw + 'x' + vh + ' window (it is shown at x ' + row.shown[0] + ', y ' + row.shown[1] + ', ' + row.shown[2] + 'x' + row.shown[3] + ')');
    if (!h) { seen.push(name + ': the page never asked for a drawing context, nothing is drawn on it'); return row; }
    // Pixels through a small copy: the canvas's own context is never touched.
    let read = false;
    if (canvas.width > 0 && canvas.height > 0) {
      try {
        const w = Math.min(canvas.width, 256), ht = Math.min(canvas.height, 256);
        const copy = document.createElement('canvas'); copy.width = w; copy.height = ht;
        const c2 = copy.getContext('2d', {willReadFrequently: true});
        c2.drawImage(canvas, 0, 0, w, ht);
        const data = c2.getImageData(0, 0, w, ht).data, counts = new Map();
        for (let i = 0; i < data.length; i += 4) { const k = (data[i] >> 4) << 12 | (data[i + 1] >> 4) << 8 | (data[i + 2] >> 4) << 4 | (data[i + 3] >> 4); counts.set(k, (counts.get(k) || 0) + 1); }
        let flat = 0, most = 0;
        for (const [k, n] of counts) if (n > most) { most = n; flat = k; }
        const share = most / (w * ht);
        let x0 = w, y0 = ht, x1 = -1, y1 = -1;
        for (let y = 0; y < ht; y++) for (let x = 0; x < w; x++) {
          const i = 4 * (y * w + x);
          if (((data[i] >> 4) << 12 | (data[i + 1] >> 4) << 8 | (data[i + 2] >> 4) << 4 | (data[i + 3] >> 4)) !== flat) { if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; }
        }
        // A WebGL buffer is cleared after its frame unless the page keeps it: one flat colour read
        // from it says nothing about what the person sees.
        if (h.kind === '2d' || x1 >= 0) {
          read = true;
          row.one_colour_share = Math.round(1000 * share) / 1000;
          if (x1 < 0) { row.blank = true; seen.push(name + ' is blank: every pixel is the same colour'); }
          else {
            const sx = canvas.width / w, sy = canvas.height / ht;
            row.painted_bounds = [Math.round(x0 * sx), Math.round(y0 * sy), Math.round((x1 + 1) * sx), Math.round((y1 + 1) * sy)];
            seen.push(name + ': ' + Math.round(100 * share) + '% is one flat colour; the rest lies within x ' + row.painted_bounds[0] + '..' + row.painted_bounds[2] + ', y ' + row.painted_bounds[1] + '..' + row.painted_bounds[3]);
          }
        }
      } catch (_) {}
    }
    if (!read) { row.pixels = 'not_read'; seen.push(name + ': its pixels could not be read (' + h.kind + '), so this check cannot say what it shows'); }
    if (h.bounds) {
      row.calls = h.calls; row.calls_outside = h.outside; row.drawn_bounds = h.bounds.map(Math.round);
      const [bx0, by0, bx1, by1] = row.drawn_bounds, slackX = Math.max(2, canvas.width * 0.02), slackY = Math.max(2, canvas.height * 0.02);
      if (h.outside > 0 || bx0 < -slackX || by0 < -slackY || bx1 > canvas.width + slackX || by1 > canvas.height + slackY) {
        seen.push(name + ': its drawing calls reach x ' + bx0 + '..' + bx1 + ', y ' + by0 + '..' + by1 + ', beyond the ' + canvas.width + 'x' + canvas.height + ' canvas: what falls outside its edges is not visible (' + h.outside + ' of ' + h.calls + ' calls landed wholly outside)');
      }
    }
    return row;
  });
  // Controls no scrolling can reach (left of or above the page), and a page wider than the window.
  const lost = Array.from(document.querySelectorAll(CLICKABLE + ',' + FIELDS)).filter(visible).filter(el => {
    const r = el.getBoundingClientRect();
    return r.right + window.scrollX <= 0 || r.bottom + window.scrollY <= 0;
  }).map(el => nameOf(el).slice(0, 60) || roleOf(el)).slice(0, 8);
  if (lost.length) seen.push('controls placed outside the page, where no scrolling reaches them: ' + lost.join(' | '));
  const wide = document.documentElement.scrollWidth;
  if (wide > vw + 2) seen.push('the page is ' + wide + ' px wide in a ' + vw + ' px window: it scrolls sideways');
  return {drawing: rows, seen: seen.slice(0, 12)};
};
const run = async (step) => {
  const action = step.action, target = step.target || '', text = step.text || '';
  // A page with no control at all: a click on a name it does not have can only be on its drawing
  // (a thing drawn in a canvas has no accessible name). With controls, a missing name stays an error.
  const onDrawing = action === 'click' && (!norm(target)
    || (controls().length === 0 && surface() !== document.body && !find(CLICKABLE, target).el));
  if (onDrawing) {
    // A click on the page's own drawing (a canvas scene, an SVG): at its centre.
    const el = surface();
    const [x, y] = centre(el);
    const top = document.elementFromPoint(x, y) || el;
    for (const type of ['pointerdown', 'mousedown']) pointAt(top, type, x, y, 1);
    for (const type of ['pointerup', 'mouseup', 'click']) pointAt(top, type, x, y, 0);
    await settle();
    return {ok: true, role: top.tagName.toLowerCase(), on: 'drawing'};
  }
  if (action === 'drag') {
    // A drag of dx,dy pixels from the centre of the named control or of the page's drawing,
    // across several frames as a hand moves.
    const found = norm(target) ? find('canvas,svg,input[type=range],[aria-label],' + CLICKABLE, target) : {el: surface()};
    if (!found.el) return {ok: false, error: found.error, detail: found.detail};
    const parts = (text || '200,0').split(',').map(Number);
    if (parts.length !== 2 || parts.some(n => !Number.isFinite(n) || Math.abs(n) > 2000)) return {ok: false, error: 'bad_drag', detail: text};
    const [x0, y0] = centre(found.el);
    const at = document.elementFromPoint(x0, y0) || found.el;
    pointAt(at, 'pointerdown', x0, y0, 1); pointAt(at, 'mousedown', x0, y0, 1);
    const moves = 12;
    for (let i = 1; i <= moves; i++) {
      await frame();
      const x = x0 + parts[0] * i / moves, y = y0 + parts[1] * i / moves;
      pointAt(at, 'pointermove', x, y, 1); pointAt(at, 'mousemove', x, y, 1);
    }
    const [x1, y1] = [x0 + parts[0], y0 + parts[1]];
    pointAt(at, 'pointerup', x1, y1, 0); pointAt(at, 'mouseup', x1, y1, 0);
    await settle(true);
    return {ok: true, role: at.tagName.toLowerCase()};
  }
  if (action === 'hold') {
    // A key held down for the step's seconds, repeating as a keyboard does, then released.
    const name = text || 'ArrowUp';
    if (!validKey(name)) return {ok: false, error: 'bad_key', detail: name};
    const el = document.activeElement || document.body;
    const until = Date.now() + 1000 * Math.min(Math.max(Number(step.seconds) || 1, 0.1), 5);
    keyEvent(el, 'keydown', keyName(name), false);
    while (Date.now() < until) { await sleep(50); keyEvent(el, 'keydown', keyName(name), true); }
    keyEvent(el, 'keyup', keyName(name), false);
    await settle();
    return {ok: true};
  }
  if (action === 'wait_for') {
    const wanted = low(text);
    if (!wanted) return {ok: false, error: 'missing_text'};
    const start = performance.now(), timeout = 1000 * Math.min(Number(step.seconds) || 5, 50);
    for (;;) {
      const actual = document.body && visible(document.body) ? norm(document.body.innerText) : '';
      const elapsed = performance.now() - start;
      const at = low(actual).indexOf(wanted);
      if (at >= 0) {
        // Record the observation itself. A transient status may change before the screenshot.
        return {ok: true, waited_ms: Math.round(elapsed), matched: actual.slice(Math.max(0,at-60),at+wanted.length+60)};
      }
      if (elapsed >= timeout) return {ok: false, error: 'text_not_seen', waited_ms: Math.round(elapsed)};
      await sleep(Math.min(100, timeout - elapsed));
    }
  }
  if (action === 'wait') {
    const start = performance.now();
    await sleep(1000 * Math.min(Math.max(Number(step.seconds) || 1, 0.1), 5));
    return {ok: true, waited_ms: Math.round(performance.now()-start)};
  }
  if (action === 'click') {
    const found = find(CLICKABLE, target);
    if (!found.el) return {ok: false, error: found.error, detail: found.detail};
    const el = found.el;
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') return {ok: false, error: 'disabled', detail: nameOf(el)};
    el.scrollIntoView({block: 'center', inline: 'center'});
    const r = el.getBoundingClientRect();
    const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    if (top && top !== el && !el.contains(top) && !(top.control === el) && !(el.control === top)) {
      return {ok: false, error: 'covered', detail: (top.tagName || '').toLowerCase() + ' ' + nameOf(top).slice(0, 60)};
    }
    mouse(el, 'pointerdown'); mouse(el, 'mousedown');
    if (el.focus) el.focus();
    mouse(el, 'pointerup'); mouse(el, 'mouseup');
    el.click();
    await settle();
    return {ok: true, role: roleOf(el)};
  }
  if (action === 'type') {
    const found = find(FIELDS, target);
    if (!found.el) return {ok: false, error: found.error, detail: found.detail};
    const el = found.el;
    if (el.disabled || el.readOnly) return {ok: false, error: 'disabled', detail: nameOf(el)};
    el.scrollIntoView({block: 'center'});
    el.focus();
    if (el.tagName.toLowerCase() === 'select') {
      const option = Array.from(el.options).find(o => low(o.text) === low(text) || low(o.value) === low(text));
      if (!option) return {ok: false, error: 'no_option', detail: Array.from(el.options).map(o => norm(o.text)).join(' | ')};
      el.value = option.value;
      el.dispatchEvent(new Event('input', {bubbles: true}));
      el.dispatchEvent(new Event('change', {bubbles: true}));
    } else if (el.isContentEditable) {
      el.textContent = '';
      for (const ch of text) { key(el, ch); el.textContent += ch; el.dispatchEvent(new InputEvent('input', {bubbles: true, data: ch, inputType: 'insertText'})); }
    } else {
      const proto = el.tagName.toLowerCase() === 'textarea' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      const set = Object.getOwnPropertyDescriptor(proto, 'value').set;
      set.call(el, '');
      for (const ch of text) {
        key(el, ch);
        set.call(el, el.value + ch);
        el.dispatchEvent(new InputEvent('input', {bubbles: true, data: ch, inputType: 'insertText'}));
      }
      el.dispatchEvent(new Event('change', {bubbles: true}));
    }
    await settle();
    return {ok: true, role: roleOf(el)};
  }
  if (action === 'press') {
    const name = text || 'Enter';
    if (!validKey(name)) return {ok: false, error: 'bad_key', detail: name};
    let el = document.activeElement || document.body;
    if (target) {
      const found = find(FIELDS + ',' + CLICKABLE, target);
      if (!found.el) return {ok: false, error: found.error, detail: found.detail};
      el = found.el; el.focus();
    }
    key(el, keyName(name));
    // A real Enter in a form field submits the form; a synthetic key event does not.
    if (name === 'Enter' && el.form && el.tagName.toLowerCase() === 'input') el.form.requestSubmit();
    await settle();
    return {ok: true};
  }
  return {ok: false, error: 'bad_action', detail: String(action)};
};
"""

/// The proxy's address: accepts every connection, records the first request line, sends nothing.
final class Sink {
    let port: UInt16
    private let socket: Int32
    private let lock = NSLock()
    private var seen: [String] = []
    var targets: [String] { lock.lock(); defer { lock.unlock() }; return seen }

    init() {
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        address.sin_port = 0
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        let bound = withUnsafeMutablePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, length) == 0 && getsockname(fd, $0, &length) == 0 }
        }
        guard fd >= 0, bound, listen(fd, 16) == 0 else { fail("proxy sink: cannot listen") }
        socket = fd
        port = UInt16(bigEndian: address.sin_port)
        Thread.detachNewThread { [self] in
            while true {
                let client = accept(socket, nil, nil)
                if client < 0 { return }
                var wait = timeval(tv_sec: 1, tv_usec: 0)
                setsockopt(client, SOL_SOCKET, SO_RCVTIMEO, &wait, socklen_t(MemoryLayout<timeval>.size))
                var buffer = [UInt8](repeating: 0, count: 512)
                let count = read(client, &buffer, buffer.count)
                close(client)
                let line = count > 0 ? String(decoding: buffer[0..<count], as: UTF8.self).components(separatedBy: "\r\n")[0] : "connection"
                lock.lock(); if seen.count < MAX_CONSOLE { seen.append(String(line.prefix(200))) }; lock.unlock()
            }
        }
    }
}

let sink = Sink()

final class Check: NSObject, WKNavigationDelegate, WKScriptMessageHandler, WKUIDelegate, WKDownloadDelegate {
    let request: [String: Any]
    let origin: String
    let webView: WKWebView
    let window: NSWindow
    var console: [[String: String]] = []
    var webgpu: [String] = []
    var blocked: [String] = []
    var downloads: [[String: Any]] = []
    var downloadCount = 0
    private var receiving: [WKDownload: (row: Int, url: URL)] = [:]
    var status: Int? = nil
    var loading = 0
    var loadError: String? = nil
    var loaded = false

    init(request: [String: Any], origin: String, rules: WKContentRuleList) {
        self.request = request
        self.origin = origin
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        // Second wall: every connection WebKit opens goes to the sink below, except the page's own
        // address. A navigation the policy cancels can still open its connection first (measured).
        var proxy = ProxyConfiguration(httpCONNECTProxy: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: sink.port)!), tlsOptions: nil)
        proxy.allowFailover = false
        proxy.excludedDomains = ["127.0.0.1"]
        config.websiteDataStore.proxyConfigurations = [proxy]
        config.userContentController.add(rules)
        config.userContentController.addUserScript(WKUserScript(source: consoleHook, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        // Off screen the page counts as hidden: without this its timers run once a second at most.
        config.preferences.inactiveSchedulingPolicy = .none
        let width = (request["width"] as? Int) ?? 1024, height = (request["height"] as? Int) ?? 768
        let frame = NSRect(x: 0, y: 0, width: width, height: height)
        webView = WKWebView(frame: frame, configuration: config)
        window = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = webView
        super.init()
        config.userContentController.add(self, name: "earendel")
        webView.navigationDelegate = self
        webView.uiDelegate = self
        // A window that is not on a screen counts as hidden: WebKit then runs no animation frame
        // at all (measured 2026-11-24: 0 frames, also when ordered in outside every screen), so a
        // page whose loop throws passed. The window is transparent, ignores the mouse and keeps
        // one pixel on the main screen's corner: frames run (about 50 a second), the person sees
        // nothing and keeps the focus.
        window.ignoresMouseEvents = true
        window.alphaValue = 0
        window.level = .floating
        let screen = NSScreen.screens.first?.frame ?? .zero
        window.setFrameOrigin(NSPoint(x: screen.minX - frame.width + 1, y: screen.minY - frame.height + 1))
        // `hidden` (tests): as with the display off or the screen locked, the window is not shown.
        if (request["hidden"] as? Bool) != true { window.orderFrontRegardless() }
    }

    func allowed(_ url: URL?) -> Bool {
        guard let url else { return false }
        let text = url.absoluteString
        return text == "about:blank" || text.hasPrefix(origin + "/") || text == origin
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any] else { return }
        if (body["kind"] as? String) == "blocked" {
            if blocked.count < MAX_CONSOLE { blocked.append((body["text"] as? String) ?? "?") }
            return
        }
        // Page data, bounded across frames and reloads. Keep it out of the console fault count.
        if (body["kind"] as? String) == "webgpu" {
            if webgpu.count < 3, let text = body["text"] as? String {
                let line = String(text.prefix(500))
                if !line.isEmpty && !webgpu.contains(line) { webgpu.append(line) }
            }
            return
        }
        guard console.count < MAX_CONSOLE else { return }
        console.append(["kind": (body["kind"] as? String) ?? "console", "text": (body["text"] as? String) ?? ""])
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        // Only a download attribute on a local Blob. Never navigate to the Blob or
        // follow a link to another origin. Each check can inspect at most four files.
        if action.shouldPerformDownload, action.request.url?.absoluteString.hasPrefix("blob:" + origin + "/") == true,
           downloadCount < 4 {
            downloadCount += 1
            decisionHandler(.download)
            return
        }
        if allowed(action.request.url) { decisionHandler(.allow); return }
        if blocked.count < MAX_CONSOLE { blocked.append(action.request.url?.absoluteString ?? "?") }
        decisionHandler(.cancel)
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        let url = ruleStoreDir.appendingPathComponent(UUID().uuidString)
        receiving[download] = (downloads.count, url)
        downloads.append(["state": "timeout"])
        download.delegate = self
    }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String,
                  completionHandler: @escaping (URL?) -> Void) {
        guard let file = receiving[download] else { completionHandler(nil); return }
        // The name is untrusted display text only. Never use it to create a path.
        downloads[file.row]["name"] = String(suggestedFilename.unicodeScalars.prefix(120))
        let length = response.expectedContentLength
        guard (0...4 * 1024 * 1024).contains(length) else {
            downloads[file.row]["state"] = length < 0 ? "size_unknown" : "too_large"
            receiving.removeValue(forKey: download)
            completionHandler(nil)
            return
        }
        completionHandler(file.url)
    }

    func downloadDidFinish(_ download: WKDownload) {
        guard let file = receiving.removeValue(forKey: download) else { return }
        defer { try? FileManager.default.removeItem(at: file.url) }
        guard let bytes = try? Data(contentsOf: file.url) else { downloads[file.row]["state"] = "unreadable"; return }
        downloads[file.row]["state"] = "received"
        downloads[file.row]["bytes"] = bytes.count
        downloads[file.row]["sha256"] = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        guard let file = receiving.removeValue(forKey: download) else { return }
        downloads[file.row]["state"] = "failed"
        try? FileManager.default.removeItem(at: file.url)
    }

    func finishDownloads() {
        _ = wait(until: min(deadline, Date().addingTimeInterval(2))) {
            self.receiving.isEmpty && self.downloads.count == self.downloadCount
        }
        for download in Array(receiving.keys) { download.cancel(nil) }
        while downloads.count < downloadCount { downloads.append(["state": "timeout"]) }
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        if response.isForMainFrame, let http = response.response as? HTTPURLResponse { status = http.statusCode }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if blocked.count < MAX_CONSOLE { blocked.append("window: " + (action.request.url?.absoluteString ?? "?")) }
        return nil
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) { loading += 1 }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { loading = max(0, loading - 1); loaded = true }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        loading = max(0, loading - 1); loadError = error.localizedDescription
    }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        loading = max(0, loading - 1); loadError = error.localizedDescription
    }

    // Alerts and confirms answer at once (a person would press OK); their text is reported.
    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
        if console.count < MAX_CONSOLE { console.append(["kind": "alert", "text": String(message.prefix(500))]) }
        completionHandler()
    }
    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void) {
        if console.count < MAX_CONSOLE { console.append(["kind": "alert", "text": String(message.prefix(500))]) }
        completionHandler(true)
    }
}

/// The page the helper sends frame ticks to while it waits (set once the page is loading).
var ticking: WKWebView? = nil
var lastTick = Date.distantPast

/// Spin the main run loop until `done()` or the deadline. AppKit's events are dequeued too:
/// without them the window's on-screen state never reaches WebKit and no frame runs (measured).
/// Every ~25 ms a frame tick goes to the page, which drives its animation frames when the display
/// is off or the screen locked (WebKit then runs none and slows hidden timers to a few a second).
func wait(until deadline: Date, _ done: () -> Bool) -> Bool {
    while !done() {
        if Date() >= deadline { return false }
        if let page = ticking, Date().timeIntervalSince(lastTick) >= 0.025 {
            lastTick = Date()
            page.evaluateJavaScript("if (window.__earendelFrames) window.__earendelFrames.t++; window.dispatchEvent(new Event('earendel-tick')); 0", in: nil, in: .defaultClient) { _ in }
        }
        let slice = Date().addingTimeInterval(0.02)
        if let event = NSApplication.shared.nextEvent(matching: .any, until: slice, inMode: .default, dequeue: true) {
            NSApplication.shared.sendEvent(event)
        }
    }
    return true
}

func call(_ check: Check, _ body: String, _ arguments: [String: Any], until deadline: Date) -> Result<Any, Error>? {
    var answer: Result<Any, Error>? = nil
    check.webView.callAsyncJavaScript(body, arguments: arguments, in: nil, in: .defaultClient) { answer = $0 }
    _ = wait(until: deadline) { answer != nil }
    return answer
}

func emit(_ value: [String: Any]) -> Never {
    let data = (try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])) ?? Data("{}".utf8)
    FileHandle.standardOutput.write(data)
    FileHandle.standardOutput.write(Data("\n".utf8))
    exit(0)
}

let input: Data
if CommandLine.arguments.count == 2 {
    guard let data = FileManager.default.contents(atPath: CommandLine.arguments[1]) else { fail("cannot read \(CommandLine.arguments[1])") }
    input = data
} else {
    input = FileHandle.standardInput.readDataToEndOfFile()
}
guard let request = (try? JSONSerialization.jsonObject(with: input)) as? [String: Any],
      let address = request["url"] as? String, let url = URL(string: address),
      url.scheme == "http", url.host == "127.0.0.1", let port = url.port else { fail("request needs url http://127.0.0.1:PORT/...") }
let origin = "http://127.0.0.1:\(port)"
let steps = (request["steps"] as? [[String: Any]]) ?? []
let timeout = min(max((request["timeout"] as? Double) ?? 20, 2), 120)
let started = Date()
let deadline = started.addingTimeInterval(timeout)

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
// No App Nap or timer coalescing while the page is checked: hidden (display off, screen locked) its
// frames run on timers, which macOS would otherwise slow to a few a second (measured).
let activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical, .idleSystemSleepDisabled],
                                                     reason: "Earendel checks a page")
_ = activity
// The display stays on while the page is checked (released when the helper exits).
var displayAwake: IOPMAssertionID = 0
IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString, IOPMAssertionLevel(kIOPMAssertionLevelOn),
                            "Earendel checks a page" as CFString, &displayAwake)
app.finishLaunching()

// Every load is blocked except the page's own origin (and inline data/blob URLs): no network.
let escaped = NSRegularExpression.escapedPattern(for: origin + "/")
let rulesJSON = """
[{"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
 {"trigger": {"url-filter": "^\(escaped.replacingOccurrences(of: "\\", with: "\\\\"))"}, "action": {"type": "ignore-previous-rules"}},
 {"trigger": {"url-filter": "^data:"}, "action": {"type": "ignore-previous-rules"}},
 {"trigger": {"url-filter": "^blob:"}, "action": {"type": "ignore-previous-rules"}},
 {"trigger": {"url-filter": "^about:"}, "action": {"type": "ignore-previous-rules"}}]
"""
let ruleStoreDir = FileManager.default.temporaryDirectory.appendingPathComponent("earendel-web-check-" + UUID().uuidString)
do { try FileManager.default.createDirectory(at: ruleStoreDir, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700]) }
catch { fail("cannot create private check directory") }
guard let store = WKContentRuleListStore(url: ruleStoreDir) else { fail("no content rule store") }
var compiled: WKContentRuleList? = nil
var compileError: Error? = nil
var compiling = true
store.compileContentRuleList(forIdentifier: "earendel-local-only", encodedContentRuleList: rulesJSON) { list, error in
    compiled = list; compileError = error; compiling = false
}
_ = wait(until: Date().addingTimeInterval(20)) { !compiling }
guard let rules = compiled else { fail("content rules: \(compileError.map { "\($0)" } ?? "timeout")") }

let check = Check(request: request, origin: origin, rules: rules)
var result: [String: Any] = ["url": address, "ok": false]

final class PrintResult: NSObject {
    var saved: Bool?
    @objc func finished(_ operation: NSPrintOperation, success: Bool, context: UnsafeMutableRawPointer?) {
        saved = success
    }
}

// Use WebKit's print layout (including print CSS, pagination and page breaks).
func printFacts(_ webView: WKWebView, in directory: URL) -> [String: Any]? {
    let pdf = directory.appendingPathComponent(UUID().uuidString + ".pdf")
    defer { try? FileManager.default.removeItem(at: pdf) }
    let info = NSPrintInfo(dictionary: [.jobSavingURL: pdf])
    info.jobDisposition = .save
    info.paperSize = NSSize(width: 595.28, height: 841.89) // A4 in points
    info.topMargin = 28; info.bottomMargin = 28
    info.leftMargin = 28; info.rightMargin = 28
    let operation = webView.printOperation(with: info)
    operation.showsPrintPanel = false
    operation.showsProgressPanel = false
    guard let window = webView.window else { return nil }
    // WebKit paginates asynchronously on the main run loop while AppKit prints on its worker.
    let completion = PrintResult()
    operation.canSpawnSeparateThread = true
    operation.runModal(for: window, delegate: completion, didRun: #selector(PrintResult.finished), contextInfo: nil)
    while completion.saved == nil && Date() < deadline {
        RunLoop.current.run(until: Date().addingTimeInterval(0.02))
    }
    guard completion.saved == true, let document = CGPDFDocument(pdf as CFURL),
          let page = document.page(at: document.numberOfPages) else { return nil }
    var facts: [String: Any] = ["pages": document.numberOfPages]
    // Count rows with visible ink instead of total ink: a full page of sparse text
    // occupies much of its height, a lone running footer only a handful of rows.
    let width = 300, height = 424
    guard let image = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
                                space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue),
          let bytes = image.data?.assumingMemoryBound(to: UInt8.self) else { return facts }
    let bounds = CGRect(x: 0, y: 0, width: width, height: height)
    image.setFillColor(gray: 1, alpha: 1)
    image.fill(bounds)
    image.concatenate(page.getDrawingTransform(.mediaBox, rect: bounds, rotate: 0, preserveAspectRatio: true))
    image.drawPDFPage(page)
    let inkRows = (0..<height).filter { y in (0..<width).contains { x in bytes[y * width + x] < 245 } }.count
    facts["last_nearly_empty"] = inkRows * 20 <= height // at most 5% of page rows carry ink
    return facts
}

func finish(_ reason: String?, _ stepRows: [[String: Any]]) -> Never {
    result["steps"] = stepRows
    result["reason"] = reason ?? NSNull()
    result["ok"] = reason == nil
    result["status"] = check.status ?? NSNull()
    // Native frames, else the ticks the page ran on timers (display off, screen locked): the
    // page's code ran either way; frames_source says which.
    if case .success(let value)? = call(check, "const f = window.__earendelFrames || {}; return [f.n || 0, f.t || 0];", [:], until: Date().addingTimeInterval(3)),
       let pair = value as? [Int], pair.count == 2 {
        result["frames"] = pair[0] > 0 ? pair[0] : pair[1]
        result["frames_source"] = pair[0] > 0 ? "display" : "timers"
    }
    var wantsPrint = request["print"] as? Bool == true
    let read = """
    \(stepScript)
    let drawn = {drawing: [], seen: []};
    try { drawn = drawing(); } catch (_) {}
    const printCSS = Array.from(document.styleSheets).some(sheet => {
      const printMedia = media => Array.from(media || []).some(q => /\\bprint\\b/i.test(q));
      try { return printMedia(sheet.media) || Array.from(sheet.cssRules).some(rule => rule.type === CSSRule.PAGE_RULE || printMedia(rule.media)); }
      catch (_) { return false; }
    });
    return {printCSS, title: document.title, text: (document.body ? document.body.innerText : '').slice(0, \(MAX_TEXT)), controls: controls(), drawing: drawn.drawing, seen: drawn.seen};
    """
    if case .success(let value)? = call(check, read, [:], until: Date().addingTimeInterval(5)), let page = value as? [String: Any] {
        result["title"] = page["title"] ?? ""
        result["text"] = page["text"] ?? ""
        result["controls"] = page["controls"] ?? []
        result["drawing"] = page["drawing"] ?? []
        result["seen"] = page["seen"] ?? []
        wantsPrint = wantsPrint || page["printCSS"] as? Bool == true
    }
    if let path = request["screenshot"] as? String, !path.isEmpty {
        var shot: NSImage? = nil
        var shooting = true
        check.webView.takeSnapshot(with: nil) { image, _ in shot = image; shooting = false }
        _ = wait(until: Date().addingTimeInterval(5)) { !shooting }
        // One pixel per point: a Retina capture of a busy page can pass the host's 1 MiB limit.
        let size = check.webView.bounds.size
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width), pixelsHigh: Int(size.height), bitsPerSample: 8,
                                      samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
        if let shot, let bitmap, let context = NSGraphicsContext(bitmapImageRep: bitmap) {
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = context
            shot.draw(in: NSRect(origin: .zero, size: size))
            NSGraphicsContext.restoreGraphicsState()
            if let bytes = bitmap.bitmapData, bitmap.bitsPerPixel == 32 {
                let pixels = UnsafeRawPointer(bytes).assumingMemoryBound(to: UInt32.self)
                result["flat_colour"] = (0..<bitmap.pixelsHigh).allSatisfy { y in
                    let row = pixels.advanced(by: y * bitmap.bytesPerRow / 4)
                    return (0..<bitmap.pixelsWide).allSatisfy { row[$0] == pixels[0] }
                }
            }
        }
        if shot != nil, let png = bitmap?.representation(using: .png, properties: [:]), (try? png.write(to: URL(fileURLWithPath: path))) != nil {
            result["screenshot"] = true
        } else {
            result["screenshot"] = false
        }
    }
    if wantsPrint && check.loaded && reason == nil {
        result["print"] = printFacts(check.webView, in: ruleStoreDir) ?? ["unavailable": true]
    }
    if check.downloadCount > 0 {
        check.finishDownloads()
        result["downloads"] = check.downloads
    }
    result["console"] = check.console
    if !check.webgpu.isEmpty { result["webgpu"] = check.webgpu }
    result["blocked"] = check.blocked + sink.targets.map { "proxy: " + $0 }
    result["elapsed_ms"] = Int(Date().timeIntervalSince(started) * 1000)
    // emit exits the process, so a top-level defer would not run.
    try? FileManager.default.removeItem(at: ruleStoreDir)
    emit(result)
}

check.webView.load(URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout))
if !wait(until: deadline, { (check.loaded && check.loading == 0) || check.loadError != nil }) { finish("timeout", []) }
if !check.loaded { result["error"] = check.loadError ?? ""; finish("load_failed", []) }
if let code = check.status, code >= 400 { finish("http_\(code)", []) }
// The host's own frame counter, in its content world: frames the browser rendered, whatever the
// page does. Zero frames means the check could not see the page run (the screen is asleep).
let counter = "if (!window.__earendelFrames) { window.__earendelFrames = {n: 0, t: 0}; const f = () => { window.__earendelFrames.n++; requestAnimationFrame(f); }; requestAnimationFrame(f); } return true;"
_ = call(check, counter, [:], until: deadline)
ticking = check.webView
// The page runs for a second as a person would watch it (timers, local data, animation frames):
// an error in a later frame of its loop is seen.
_ = wait(until: min(deadline, Date().addingTimeInterval(OBSERVE_AFTER_LOAD))) { false }
func pageText() -> String {
    if case .success(let value)? = call(check, stepScript + "\nreturn shown();", [:], until: min(deadline, Date().addingTimeInterval(3))) { return (value as? String) ?? "" }
    return ""
}
result["text_before"] = pageText()

var rows: [[String: Any]] = []
for (index, step) in steps.prefix(20).enumerated() {
    var row: [String: Any] = ["step": index + 1, "action": step["action"] ?? "", "target": step["target"] ?? "", "text": step["text"] ?? ""]
    if (step["action"] as? String) == "reload" {
        // As a person pressing ⌘R: the same data store, so what the page stored is still there.
        check.loaded = false
        check.loadError = nil
        check.webView.reload()
        if !wait(until: deadline, { (check.loaded && check.loading == 0) || check.loadError != nil }) { rows.append(row.merging(["ok": false, "error": "timeout"]) { $1 }); finish("timeout", rows) }
        if let error = check.loadError { rows.append(row.merging(["ok": false, "error": error]) { $1 }); finish("step_failed", rows) }
        _ = call(check, counter, [:], until: deadline)
        _ = wait(until: min(deadline, Date().addingTimeInterval(OBSERVE_AFTER_LOAD))) { false }
        row["ok"] = true
        row["page_text"] = pageText()
        rows.append(row)
        continue
    }
    let body = stepScript + "\nreturn await run(step);"
    guard let answer = call(check, body, ["step": step], until: deadline) else { rows.append(row.merging(["ok": false, "error": "timeout"]) { $1 }); finish("timeout", rows) }
    switch answer {
    case .success(let value):
        let outcome = (value as? [String: Any]) ?? ["ok": false, "error": "no_answer"]
        row.merge(outcome) { $1 }
    case .failure:
        // A navigation can finish a click. It cannot confirm that any text appeared.
        if step["action"] as? String == "wait_for" {
            row["ok"] = false
            row["error"] = "observation_interrupted"
        } else {
            row["ok"] = true
            row["navigated"] = true
        }
    }
    _ = wait(until: deadline) { check.loading == 0 }
    // The page keeps running after the step; what it shows then is the step's result.
    _ = wait(until: min(deadline, Date().addingTimeInterval(OBSERVE_AFTER_STEP))) { false }
    row["page_text"] = pageText()
    rows.append(row)
    if (row["ok"] as? Bool) != true { finish("step_failed", rows) }
}
finish(nil, rows)
