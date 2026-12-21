// node shell/dev-checks/offline-preflight.mjs /path/to/Earendel.app
// macOS operator check. Uses the bundled web_check and a shell child, no model.
// Direct network policy only. Separate apps and local relays are outside this check.
import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { createSocket } from 'node:dgram'
import { mkdtemp, readdir, rm } from 'node:fs/promises'
import { createServer } from 'node:http'
import { createConnection } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const script = fileURLToPath(import.meta.url)
const policy = fileURLToPath(new URL('loopback-only.sb', import.meta.url))

// Reserved documentation addresses. A timeout or an absent route is inconclusive.
async function checkChild(url, expected) {
  assert.match(url, /^http:\/\/127\.0\.0\.1:\d+\/token$/)
  assert.equal(await (await fetch(url)).text(), expected)
  const denied = {}
  for (const [family, host] of [[4, '192.0.2.1'], [6, '2001:db8::1']]) {
    const tcp = createConnection({ host, port: 443, timeout: 1500 })
    const udp = createSocket('udp' + family)
    try {
      denied['tcp' + family] = await new Promise(resolve => {
        tcp.once('error', error => resolve(error.code))
        tcp.once('timeout', () => resolve('timeout'))
        tcp.once('connect', () => resolve('connected'))
      })
      denied['udp' + family] = await new Promise(resolve => {
        udp.once('error', error => resolve(error.code))
        udp.send('test', 443, host, error => resolve(error?.code ?? 'sent'))
      })
    } finally {
      tcp.destroy()
      udp.close()
    }
  }
  for (const code of Object.values(denied)) assert.match(code, /^(EPERM|EACCES)$/, JSON.stringify(denied))
  console.log(JSON.stringify(denied))
}

async function serve(servers, handler) {
  const server = createServer(handler)
  servers.push(server)
  await new Promise((resolve, reject) => {
    server.once('error', reject)
    server.listen(0, '127.0.0.1', resolve)
  })
  return 'http://127.0.0.1:' + server.address().port
}

async function preflight(app) {
  assert.ok(app, 'Provide a trusted Earendel.app bundle path')
  const bin = join(app, 'Contents', 'Resources', 'developer-support', 'bin')
  const checks = (await readdir(bin)).filter(file => /^web_check-[0-9a-f]{16}$/.test(file))
  assert.equal(checks.length, 1, 'Expected one packaged web_check')
  const home = await mkdtemp(join(tmpdir(), 'earendel-offline-'))
  const env = { HOME: home, CFFIXED_USER_HOME: home, TMPDIR: home, PATH: '/usr/bin:/bin' }
  const servers = []
  function run(args, input = '') {
    return new Promise((resolve, reject) => {
      const child = execFile('/usr/bin/sandbox-exec', ['-f', policy, ...args],
        { env, timeout: 22000 }, (err, stdout) => err ? reject(err) : resolve(stdout))
      child.stdin.on('error', reject)
      child.stdin.end(input)
    }).then(JSON.parse)
  }
  try {
    const nonce = randomUUID()
    const otherHits = []
    const other = await serve(servers, (req, res) => {
      otherHits.push(req.url)
      res.setHeader('Access-Control-Allow-Origin', '*')
      res.end('unexpected')
    })
    // Prove the second listener really records requests before testing WebKit.
    await (await fetch(other + '/control')).text()
    assert.deepEqual(otherHits.splice(0), ['/control'])
    const origin = await serve(servers, (req, res) => {
      if (req.url === '/token') return res.end(nonce)
      res.setHeader('Content-Type', 'text/html')
      res.end('<!doctype html><p id="proof">WAIT</p><p id="foreign">PENDING</p>' +
        '<button onclick="setTimeout(() => proof.textContent=\'RECEIVED\', 950)">Receive</button>' +
        '<script>fetch("/token").then(r=>r.text()).then(s=>proof.textContent=s);' +
        'fetch("' + other + '/sentinel").then(()=>foreign.textContent="LEAK").catch(()=>foreign.textContent="DENIED")</script>')
    })
    const sockets = await run(['/bin/sh', '-c', '"$@"; exit $?', 'probe',
      process.execPath, script, '--child', origin + '/token', nonce])
    const browser = await run([join(bin, checks[0])], JSON.stringify({
      url: origin + '/', timeout: 12, steps: [
        { action: 'click', target: 'Receive' },
        { action: 'wait_for', text: 'RECEIVED', seconds: 3 }
      ]
    }))
    assert.deepEqual(otherHits, [])
    assert.ok(browser.text_before.includes(nonce) && browser.text_before.includes('DENIED'), browser.text_before)
    assert.equal(browser.ok, true, browser.reason)
    assert.deepEqual(browser.steps.map(row => row.ok), [true, true])
    assert.match(browser.steps[1].page_text, /RECEIVED/)
    console.log(JSON.stringify({ helper: checks[0], sockets, localFetch: true, otherHits,
      steps: browser.steps, elapsed_ms: browser.elapsed_ms }, null, 2))
  } finally {
    for (const server of servers) {
      server.closeAllConnections()
      server.close()
    }
    await rm(home, { recursive: true, force: true })
  }
}

if (process.argv[2] === '--child') await checkChild(process.argv[3], process.argv[4])
else await preflight(process.argv[2])
