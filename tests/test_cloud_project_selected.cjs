// The cloud-project notice asks the host about the model the composer shows. On a new chat Open
// WebUI 0.11.4 has removed sessionStorage.selectedModels (it writes it back only on a send), so the
// key alone named no model: the preview went out with model "" and a cloud model got no notice.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('packaging/loader.js', 'utf8');
const start = source.indexOf('// Cloud project consent before sending.');
assert.ok(start >= 0);
const code = source.slice(start, source.indexOf('\n})();', start) + 6);

function node() {
  return {style: {}, textContent: '', children: [], hidden: false,
    appendChild(n) { this.children.push(n); n.parentElement = this; return n; },
    insertBefore(n) { this.children.unshift(n); n.parentElement = this; },
    setAttribute() {}, addEventListener() {}, focus() {}};
}

async function previewModel(stored, shown) {
  const calls = [];
  const nodes = {'chat-input': node(), 'message-input-container': node()};
  nodes['chat-input'].innerText = 'Build a project';
  const env = {
    URL, Headers, Request, Response, AbortController, setTimeout, clearTimeout, setInterval() {},
    location: {href: 'http://localhost/', origin: 'http://localhost', pathname: '/'},
    sessionStorage: {getItem: () => stored},
    localStorage: {getItem: key => key === 'token' ? 'login' : ''},
    document: {readyState: 'complete', createElement: node, getElementById: id => nodes[id], addEventListener() {}},
    async fetch(input, init) {
      const req = new Request(input instanceof Request ? input : new URL(input, env.location.href), init);
      calls.push(await req.json());
      return Response.json({mode: 'local', path: '', model: '', provider: ''});
    },
  };
  env.window = env;
  if (shown !== undefined) env.__earendelSelectedModel = () => shown;
  vm.runInNewContext(code, env);
  await env.__earendelCloudProjectRefresh();
  const preview = calls.find(c => c.action === 'preview');
  assert.ok(preview, 'a preview was asked');
  return preview.model;
}

(async () => {
  // New chat: the key is gone, the selector shows a cloud model.
  assert.equal(await previewModel(null, 'cloud/chatgpt/gpt-6-sol'), 'cloud/chatgpt/gpt-6-sol');
  // A model picked after the last send: the selector wins over the stale key.
  assert.equal(await previewModel('["qwen3.6:35b-coding"]', 'cloud/chatgpt/gpt-6-sol'), 'cloud/chatgpt/gpt-6-sol');
  // The shown model not known yet: the key is the fallback.
  assert.equal(await previewModel('["qwen3.6:35b-coding"]', ''), 'qwen3.6:35b-coding');
  // Without the reasoning section loaded: the key, as before.
  assert.equal(await previewModel('["qwen3.6:35b-coding"]'), 'qwen3.6:35b-coding');
  console.log('cloud project selected model: ok');
})().catch(e => { console.error(e); process.exit(1); });
