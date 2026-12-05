// The composer's reasoning menu follows the model the selector shows, as the real page has it
// (live on 37050e03a, 2026-12-05: Arc Heavy and GPT-6-Sol both showed only Automatico and On).
// Open WebUI 0.11.4 keeps the selected model in its own state: Chat.svelte reads
// sessionStorage.selectedModels when a chat opens and removes it, and writes it back only on a
// send (its reactive save skips chats started from home). So on a new chat the key is absent, and
// after a switch inside a home-started chat it names the model of the last send.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('packaging/loader.js', 'utf8');
const start = source.indexOf('// Ragionamento in the composer');
const end = source.indexOf('// Italian for the chat.');
assert.ok(start > 0 && end > start, 'the section sits before the Italian strings');
const code = source.slice(start, end);

const storage = {};
const session = {};
const sent = [];
const timers = [];
function element(tag) {
  return {tag, style: {}, children: [], attributes: {}, textContent: '', parentElement: null, listeners: {}, className: '', id: '',
    setAttribute(key, value) { this.attributes[key] = String(value); },
    getAttribute(key) { return key in this.attributes ? this.attributes[key] : null; },
    removeAttribute(key) { delete this.attributes[key]; },
    appendChild(child) { if (child.parentElement) child.parentElement.removeChild(child); child.parentElement = this; this.children.push(child); return child; },
    removeChild(child) { this.children.splice(this.children.indexOf(child), 1); child.parentElement = null; return child; },
    insertBefore(child, ref) {
      if (child.parentElement) child.parentElement.removeChild(child);
      const at = ref ? this.children.indexOf(ref) : -1;
      child.parentElement = this;
      if (at < 0) this.children.push(child); else this.children.splice(at, 0, child);
      return child;
    },
    addEventListener(name, callback) { this.listeners[name] = callback; },
    focus() {},
    get firstElementChild() { return this.children[0] || null; },
    get lastChild() { return this.children[this.children.length - 1] || null; },
    get nextSibling() { const l = this.parentElement && this.parentElement.children; return l ? l[l.indexOf(this) + 1] || null : null; },
    get previousElementSibling() { const l = this.parentElement && this.parentElement.children; return l ? l[l.indexOf(this) - 1] || null : null; }};
}
const container = element('div');
const group = element('div');
const selector = element('div');
// Open WebUI's Selector button (id="model-selector-model-button"): its text is the model's name
// from /api/models, as Earendel's names make it.
const button = element('button');
button.id = 'model-selector-model-button';
selector.appendChild(button);
group.appendChild(selector);
container.querySelector = (s) => (s === 'div.self-end' ? group : null);
const head = element('head');
const body = element('body');
const location = {href: 'http://127.0.0.1:47321/', origin: 'http://127.0.0.1:47321', pathname: '/'};
const context = {
  location,
  localStorage: {getItem: (k) => (k in storage ? storage[k] : null), setItem: (k, v) => { storage[k] = String(v); }},
  sessionStorage: {getItem: (k) => (k in session ? session[k] : null)},
  document: {readyState: 'complete', head, body, createElement: element,
    getElementById: (id) => (id === 'message-input-container' ? container : head.children.find((c) => c.id === id) || null),
    querySelector: (s) => (/model-selector-/.test(s) ? button : null),
    addEventListener() {}},
  setInterval(callback) { timers.push(callback); },
  innerWidth: 1280, innerHeight: 800,
  addEventListener() {},
  URL, Request, Headers, JSON, AbortSignal,
};
context.window = context;
let now = 1e12;
context.Date = {now: () => now};
const level = (id, en, it) => ({id, en, it, hint_en: en + ' hint', hint_it: it + ' hint'});
// The engine's lines for these two models, as the candidate's engine answered (2026-12-05).
const TABLE = {models: {
  'qwen3.6:35b-coding': {title: 'Inkling 2 Mini', chat_default: 'auto', levels: [level('spento', 'Off', 'Spento'),
    level('low', 'Low', 'Basso'), level('medium', 'Medium', 'Medio'), level('high', 'High', 'Alto'), level('max', 'Max', 'Massimo')]},
  'cloud/chatgpt/gpt-6-sol': {levels: [level('low', 'low', 'low'), level('medium', 'medium', 'medium'), level('high', 'high', 'high')]},
}};
const MODELS = {data: [
  {id: 'qwen3.5:9b', name: 'Arc Light · Gemma 4 E4B Q8'},
  {id: 'qwen3.6:35b-coding', name: 'Arc Heavy · Inkling 2 Mini Q8'},
  {id: 'cloud/chatgpt/gpt-6-sol', name: 'GPT-6-Sol'},
]};
context.fetch = function (input, init) {
  const request = input instanceof Request ? new Request(input, init) : new Request(new URL(input, location.href), init);
  sent.push(request);
  const path = new URL(request.url).pathname;
  if (path === '/earendel/reasoning') return Promise.resolve({ok: true, json: () => Promise.resolve(TABLE)});
  // The list comes a moment after the table (live: the table at 09:09:05, the model at 09:09:06).
  if (path === '/api/models') return new Promise((r) => setTimeout(() => r({ok: true, json: () => Promise.resolve(MODELS)}), 20));
  return Promise.resolve({ok: true, json: () => Promise.resolve({})});
};
vm.runInNewContext(code, context);

const click = (node) => node.listeners.click({preventDefault() {}, stopPropagation() {}});
const tick = () => timers.forEach((f) => f());
const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0)); };
const later = () => new Promise((r) => setTimeout(r, 40));
const chat = 'http://127.0.0.1:47321/api/chat/completions';
const menu = () => body.children.find((c) => c.id === 'earendel-thinking-menu');
// Each row's name (its hint is a child node the stub does not fold into textContent).
const names = () => menu().children.filter((c) => c.attributes.role === 'menuitemradio').map((r) => r.children[0].textContent);
const send = (model) => context.window.fetch(chat, {method: 'POST', body: JSON.stringify({model})});

(async () => {
  // A page loaded after the person chose Medio: the choice is kept while the table is known and the
  // selector's name is not yet (no repair against the fallback rows: Medio → On → Automatico).
  storage['earendel-thinking-next'] = JSON.stringify({on: true, level: 'medium', picked: true});
  // A cold new chat: no sessionStorage.selectedModels, the selector shows Arc Heavy.
  button.textContent = 'Arc Heavy · Inkling 2 Mini Q8';
  tick();
  await flush();
  tick();
  assert.equal(JSON.parse(storage['earendel-thinking-next']).level, 'medium', 'not repaired while the shown model is not known');
  await later();
  tick();
  assert.deepEqual(names(), ['Automatico', 'Basso', 'Medio', 'Alto', 'Massimo'],
    'a new chat on Arc Heavy offers Inkling 2 Mini\'s own levels, not the fallback rows');
  const checked = () => menu().children.filter((c) => c.attributes.role === 'menuitemradio').filter((r) => r.attributes['aria-checked'] === 'true').map((r) => r.children[0].textContent);
  assert.deepEqual(checked(), ['Medio'], 'the saved level survives the page load');
  await send('qwen3.6:35b-coding');
  assert.equal(sent.at(-1).headers.get('X-Earendel-Thinking'), 'effort:medium');
  click(menu().children.filter((c) => c.attributes.role === 'menuitemradio')[3]);
  await send('qwen3.6:35b-coding');
  assert.equal(sent.at(-1).headers.get('X-Earendel-Thinking'), 'effort:high', 'the chosen level is sent as effort:<level>');

  // The person picks GPT-6-Sol on the same new chat: the selector changes, the key stays absent.
  button.textContent = 'GPT-6-Sol';
  tick();
  await flush();
  tick();
  assert.equal(names()[0], 'Gestito dal modello', 'a ChatGPT plan model starts with «Managed by the model»');
  assert.deepEqual(names().slice(1), ['low', 'medium', 'high']);

  // Arc Heavy again: its own levels again.
  button.textContent = 'Arc Heavy · Inkling 2 Mini Q8';
  tick();
  assert.deepEqual(names(), ['Automatico', 'Basso', 'Medio', 'Alto', 'Massimo'], 'picking the model again brings its levels back');

  // A chat started from home: the key names the model of the last send (GPT-6-Sol) while the
  // selector already shows Arc Heavy, picked after that send. The menu follows what is shown.
  location.pathname = '/c/home-started';
  session.selectedModels = JSON.stringify(['cloud/chatgpt/gpt-6-sol']);
  tick();
  assert.deepEqual(names(), ['Automatico', 'Basso', 'Medio', 'Alto', 'Massimo'], 'a stale key does not win over the selector');

  // Comparing two models: the selector says «name +1»; the first model is the one that counts.
  button.textContent = 'GPT-6-Sol +1';
  tick();
  assert.equal(names()[0], 'Gestito dal modello');

  // A name the list does not know (the selector not drawn yet, or a model added a moment ago): the
  // key, as before.
  button.textContent = '';
  session.selectedModels = JSON.stringify(['qwen3.6:35b-coding']);
  tick();
  assert.deepEqual(names(), ['Automatico', 'Basso', 'Medio', 'Alto', 'Massimo'], 'without a known name the key decides');

  // A name that is never in the list (Open WebUI's placeholder when no model is chosen): asked again
  // only when the shown name changes or a minute has passed, not every few seconds.
  button.textContent = 'Select a model';
  const asked = () => sent.filter((r) => new URL(r.url).pathname === '/api/models').length;
  tick();
  await later();
  const once = asked();
  for (let i = 0; i < 10; i++) { now += 6000; tick(); await later(); }
  assert.ok(asked() - once <= 1, `a placeholder name asked /api/models ${asked() - once} more times in 60 s`);
  button.textContent = '';

  // The list is asked once, not every second.
  const listed = sent.filter((r) => new URL(r.url).pathname === '/api/models').length;
  for (let i = 0; i < 10; i++) tick();
  await flush();
  assert.equal(sent.filter((r) => new URL(r.url).pathname === '/api/models').length, listed, 'no /api/models request per tick');
  console.log('composer thinking follows the selected model: ok');
})().catch((error) => { console.error(error); process.exit(1); });
