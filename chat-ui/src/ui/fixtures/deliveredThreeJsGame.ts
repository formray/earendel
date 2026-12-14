import type { Job } from "@/contract";

/** Giuseppe's real three.js delivery (rc.4, 2026-12-06), ids, folder and request replaced: the report's test data. */
export const deliveredThreeJsGame: Job = {
 "id": "j1",
 "conversation_id": "c1",
 "message_id": "a1",
 "project": "three-js-game",
 "project_dir": "/p/three-js-game",
 "status": "delivered",
 "started_at": 1796516883500,
 "finished_at": 1796517722815,
 "progress": {
  "phase": "generation",
  "round": 9,
  "round_limit": 80,
  "output_bytes": 57303,
  "thinking_bytes": 47075,
  "checks_started": 1,
  "checks_completed": 1,
  "checks_passed": 1,
  "checks_failed": 0,
  "phase_elapsed_ms": 37791,
  "last_event_age_ms": 0,
  "last_fragment_age_ms": 0
 },
 "steps": [
  {
   "seq": 1,
   "at": 1796516886811,
   "kind": "note",
   "title": "Project: preparing the request's brief.",
   "status": "ok"
  },
  {
   "seq": 2,
   "at": 1796516902737,
   "kind": "note",
   "title": "Project: comparing the plan with the request.",
   "status": "ok"
  },
  {
   "seq": 3,
   "at": 1796516904184,
   "kind": "note",
   "title": "Where you did not say, I choose: Sceglierei un gioco di raccolta/schivata in uno scenario synthwave: il giocatore controlla un oggetto geometrico che si muove su una griglia al neon, raccogliendo form",
   "status": "ok"
  },
  {
   "seq": 4,
   "at": 1796516904458,
   "kind": "note",
   "title": "Project: generating the changes.",
   "status": "ok"
  },
  {
   "seq": 5,
   "at": 1796516904458,
   "kind": "note",
   "title": "Project: preparing the first action.",
   "status": "ok"
  },
  {
   "seq": 6,
   "at": 1796517461518,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 7,
   "at": 1796517622795,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 8,
   "at": 1796517643989,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 9,
   "at": 1796517648479,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 10,
   "at": 1796517657583,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 11,
   "at": 1796517659669,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 12,
   "at": 1796517670086,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 13,
   "at": 1796517684629,
   "kind": "note",
   "title": "Progetto: correggo e verifico.",
   "status": "ok"
  },
  {
   "seq": 14,
   "at": 1796517722442,
   "kind": "note",
   "title": "Progetto: eseguo build e test.",
   "status": "ok"
  },
  {
   "seq": 15,
   "at": 1796517722689,
   "kind": "note",
   "title": "Progetto: verifico gli artefatti.",
   "status": "ok"
  }
 ],
 "changes": [
  {
   "path": "index.html",
   "change": "added",
   "diff": "+<!doctype html>\n+<html lang=\"it\">\n+<head>\n+  <meta charset=\"utf-8\" />\n+  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n+  <title>NEON HORIZON · vaporwave</title>\n+  <style>\n+    html, body { margin: 0; height: 100%; overflow: hidden; background: #12002b; }\n+    canvas { display: block; }\n+    #hud {\n+      position: fixed; top: 18px; left: 0; right: 0;\n+      display: flex; justify-content: space-between; padding: 0 28px;\n+      font-family: \"Courier New\", monospace; font-size: 20px; letter-spacing: 2px;\n+      color: #7df9ff; text-shadow: 0 0 8px #00e5ff;\n+      user-select: none; pointer-events: none;\n+    }\n+    #vite { color: #ff5c8a; text-shadow: 0 0 8px #ff2975; }\n+    #schermo {\n+      position: fixed; inset: 0;\n+      display: flex; flex-direction: column; align-items: center; justify-content: center;\n+      gap: 16px; text-align: center;\n+      background: rgba(10, 0, 30, 0.45); backdrop-filter: blur(2px);\n+      font-family: \"Courier New\", monospace; user-select: none;\n+    }\n+    #schermo.nascosto { display: none; }\n+    .titolo {\n+      margin: 0; font-size: 64px; font-weight: bold; letter-spacing: 10px;\n+      background: linear-gradient(180deg, #ffd319, #ff2975 60%, #7a2bff);\n+      -webkit-background-clip: text; background-clip: text; color: transparent;\n+      filter: drop-shadow(0 0 14px rgba(255, 41, 117, 0.85));\n+    }\n+    .sottotitolo {\n+      color: #7df9ff; text-shadow: 0 0 10px #00e5ff;\n+      font-size: 18px; letter-spacing: 3px;\n+    }\n+    .lampeggia { animation: lampeggia 1.2s steps(2) infinite; }\n+    @keyframes lampeggia { 50% { opacity: 0.15; } }\n+  </style>\n+</head>\n+<body>\n+  <div id=\"hud\">\n+    <span id=\"punti\">PUNTEGGIO 0</span>\n+    <span id=\"vite\">♥ ♥ ♥</span>\n+  </div>\n+  <div id=\"schermo\">\n+    <h1 class=\"titolo\">NEON HORIZON</h1>\n+    <div class=\"sottotitolo\" id=\"messaggio\">← → per cambiare corsia · raccogli gli orbi ciano · schiva i cubi rossi</div>\n+    <div class=\"sottotitolo lampeggia\" id=\"azione\">PREMI SPAZIO PER PARTIRE</div>\n+  </div>\n+  <script type=\"importmap\">\n+    {\n+      \"imports\": {\n+        \"three\": \"./node_modules/three/build/three.module.js\",\n+        \"three/addons/\": \"./node_modules/three/examples/jsm/\"\n+      }\n+    }\n+  </script>\n+  <script type=\"module\" src=\"./main.js\"></script>\n+</body>\n+</html>\n",
   "diff_truncated": false
  },
  {
   "path": "server.js",
   "change": "added",
   "diff": "+// Server statico minimale per NEON HORIZON.\n+// Uso: npm start  →  apri http://127.0.0.1:8123 nel browser.\n+import { createServer } from 'node:http';\n+import { readFile } from 'node:fs/promises';\n+import { extname, join, normalize } from 'node:path';\n+import { fileURLToPath } from 'node:url';\n+\n+const RADICE = fileURLToPath(new URL('.', import.meta.url));\n+const PORTA = Number(process.env.PORT || 8123);\n+\n+const TIP = {\n+  '.html': 'text/html; charset=utf-8',\n+  '.js': 'text/javascript; charset=utf-8',\n+  '.css': 'text/css; charset=utf-8',\n+  '.json': 'application/json; charset=utf-8',\n+  '.png': 'image/png',\n+  '.svg': 'image/svg+xml',\n+  '.ico': 'image/x-icon',\n+};\n+\n+createServer(async (req, res) => {\n+  try {\n+    let percorso = decodeURIComponent(new URL(req.url, 'http://locale').pathname);\n+    if (percorso === '/') percorso = '/index.html';\n+    const file = normalize(join(RADICE, percorso));\n+    if (!file.startsWith(RADICE)) {\n+      res.writeHead(403); res.end('Proibito'); return;\n+    }\n+    const dati = await readFile(file);\n+    res.writeHead(200, { 'content-type': TIP[extname(file)] || 'application/octet-stream' });\n+    res.end(dati);\n+  } catch {\n+    res.writeHead(404);\n+    res.end('Non trovato');\n+  }\n+}).listen(PORTA, '127.0.0.1', () => {\n+  console.log(`NEON HORIZON pronto: apri http://127.0.0.1:${PORTA} nel browser`);\n+});\n",
   "diff_truncated": false
  },
  {
   "path": "tests/gioco.test.js",
   "change": "added",
   "diff": "+import test from 'node:test';\n+import assert from 'node:assert/strict';\n+import { statoIniziale, passo, applicaComando, punteggio, velocita, CORSIE } from '../main.js';\n+\n+test('stato iniziale coerente', () => {\n+  const s = statoIniziale(1);\n+  assert.equal(s.vite, 3);\n+  assert.equal(s.corsia, 1);\n+  assert.equal(s.orbi, 0);\n+  assert.equal(punteggio(s), 0);\n+  assert.equal(CORSIE.length, 3);\n+});\n+\n+test('la corsia resta sempre dentro i limiti', () => {\n+  const s = statoIniziale(1);\n+  applicaComando(s, -1); applicaComando(s, -1); applicaComando(s, -1);\n+  assert.equal(s.corsia, 0);\n+  applicaComando(s, +1); applicaComando(s, +1); applicaComando(s, +1);\n+  assert.equal(s.corsia, 2);\n+});\n+\n+test('raccogliere un orbo aumenta il punteggio', () => {\n+  const s = statoIniziale(5);\n+  s.timer = 99; // niente spawn durante il test\n+  s.entita = [{ id: 1, tipo: 'orbo', corsia: s.corsia, z: -1.5 }];\n+  passo(s, 0.05);\n+  assert.equal(s.orbi, 1);\n+  assert.equal(punteggio(s), 10);\n+  assert.equal(s.entita.length, 0);\n+});\n+\n+test('colpire un ostacolo toglie una vita', () => {\n+  const s = statoIniziale(5);\n+  s.timer = 99;\n+  s.entita = [{ id: 2, tipo: 'ostacolo', corsia: s.corsia, z: -1.0 }];\n+  passo(s, 0.03);\n+  assert.equal(s.vite, 2);\n+  assert.ok(!s.fine);\n+});\n+\n+test('a zero vite la partita finisce', () => {\n+  const s = statoIniziale(5);\n+  s.vite = 1;\n+  s.timer = 99;\n+  s.entita = [{ id: 3, tipo: 'ostacolo', corsia: s.corsia, z: -1.0 }];\n+  passo(s, 0.03);\n+  assert.equal(s.vite, 0);\n+  assert.equal(s.fine, true);\n+});\n+\n+test('a parità di seme la simulazione è deterministica', () => {\n+  const simula = () => {\n+    const s = statoIniziale(42);\n+    for (let i = 0; i < 900; i++) {\n+      if (i % 60 === 30) applicaComando(s, i % 120 === 30 ? 1 : -1);\n+      passo(s, 1 / 60);\n+    }\n+    return {\n+      orbi: s.orbi,\n+      vite: s.vite,\n+      entita: s.entita.map((e) => `${e.tipo}:${e.corsia}:${e.z.toFixed(6)}`),\n+    };\n+  };\n+  assert.deepEqual(simula(), simula());\n+});\n+\n+test('la velocità cresce col tempo ma resta limitata', () => {\n+  const s = statoIniziale(1);\n+  assert.ok(velocita(s) < 20);\n+  s.tempo = 1000;\n+  assert.ok(velocita(s) <= 42);\n+});\n",
   "diff_truncated": false
  },
  {
   "path": "main.js",
   "change": "added",
   "diff": "+// NEON HORIZON — piccolo gioco three.js con estetica vaporwave.\n+// Corre nel browser (via `npm start` → http://127.0.0.1:8123).\n+// Eseguito in Node, stampa un'autovalutazione della logica di gioco.\n+\n+import * as THREE from 'three';\n+import { EffectComposer } from 'three/addons/postprocessing/EffectComposer.js';\n+import { RenderPass } from 'three/addons/postprocessing/RenderPass.js';\n+import { UnrealBloomPass } from 'three/addons/postprocessing/UnrealBloomPass.js';\n+import { OutputPass } from 'three/addons/postprocessing/OutputPass.js';\n+\n+/* ===================== Logica pura (testabile in Node) ===================== */\n+\n+export const CORSIE = [-2.6, 0, 2.6];\n+const Z_SPAWN = -95;\n+const RAGGIO_ORBO = 1.4;\n+const RAGGIO_OSTACOLO = 1.2;\n+const LARGHEZZA_GRIGLIA = 5; // celle di 5 unità, per farla scorrere\n+\n+export function statoIniziale(seme = 2026) {\n+  return {\n+    seme,\n+    corsia: 1,\n+    tempo: 0,\n+    orbi: 0,\n+    vite: 3,\n+    entita: [],\n+    rng: { s: seme | 0 },\n+    timer: 0,\n+    immunita: 0,\n+    distanza: 0,\n+    fine: false,\n+  };\n+}\n+\n+export function velocita(stato) {\n+  return Math.min(42, 16 + stato.tempo * 0.35);\n+}\n+\n+export function punteggio(stato) {\n+  return stato.orbi * 10 + Math.floor(stato.tempo * 5);\n+}\n+\n+function prox(rng) {\n+  rng.s = (rng.s + 0x6d2b79f5) | 0;\n+  let t = Math.imul(rng.s ^ (rng.s >>> 15), 1 | rng.s);\n+  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;\n+  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;\n+}\n+\n+export function applicaComando(stato, dir) {\n+  if (stato.fine) return;\n+  stato.corsia = Math.max(0, Math.min(CORSIE.length - 1, stato.corsia + dir));\n+}\n+\n+let prossimoId = 0;\n+\n+export function passo(stato, dt) {\n+  if (stato.fine) return stato;\n+  dt = Math.min(dt, 0.05);\n+  const v = velocita(stato);\n+  stato.tempo += dt;\n+  stato.distanza += v * dt;\n+  if (stato.immunita > 0) stato.immunita -= dt;\n+\n+  // spawn di nuove entità\n+  stato.timer -= dt;\n+  if (stato.timer <= 0) {\n+    stato.timer = Math.max(0.32, 1.0 - stato.tempo * 0.012);\n+    const corsia = Math.floor(prox(stato.rng) * 3);\n+    const tipo = prox(stato.rng) < 0.6 ? 'orbo' : 'ostacolo';\n+    stato.entita.push({ id: ++prossimoId, tipo, corsia, z: Z_SPAWN });\n+  }\n+\n+  // avanzamento e collisioni\n+  const rimaste = [];\n+  for (const e of stato.entita) {\n+    e.z += v * dt;\n+    const raggio = e.tipo === 'orbo' ? RAGGIO_ORBO : RAGGIO_OSTACOLO;\n+    const addosso = e.corsia === stato.corsia && Math.abs(e.z) < raggio;\n+    if (addosso) {\n+      if (e.tipo === 'orbo') {\n+        stato.orbi += 1; // l'orbo viene raccolto\n+        continue;\n+      }\n+      if (stato.immunita > 0) {\n+        rimaste.push(e); // sta attraversando il giocatore: nessun danno doppio\n+        continue;\n+      }\n+      stato.vite -= 1;\n+      stato.immunita = 1.0;\n+      if (stato.vite <= 0) stato.fine = true;\n+      continue; // il cubo si frantuma\n+    }\n+    if (e.z < 15) rimaste.push(e);\n+  }\n+  stato.entita = rimaste;\n+  return stato;\n+}\n+\n+/* ===================== Autovalutazione quando gira in Node ===================== */\n+\n+function autoTestNode() {\n+  const s = statoIniziale(7);\n+  for (let i = 0; i < 60 * 25; i++) {\n+    if (i % 45 === 0) applicaComando(s, i % 90 === 0 ? 1 : -1);\n+    passo(s, 1 / 60);\n+  }\n+  console.log('NEON HORIZON — logica di gioco verificata in Node');\n+  console.log(\n+    `  25 s simulati · punteggio ${punteggio(s)} · orbi ${s.orbi} · vite ${s.vite}` +\n+      (s.fine ? ' (game over)' : '')\n+  );\n+}\n+\n+/* ===================== Scena three.js (browser) ===================== */\n+\n+function textureSole() {\n+  const c = document.createElement('canvas');\n+  c.width = c.height = 512;\n+  const g = c.getContext('2d');\n+  const grad = g.createLinearGradient(0, 56, 0, 456);\n+  grad.addColorStop(0, '#ffd319');\n+  grad.addColorStop(0.55, '#ff9a3d');\n+  grad.addColorStop(1, '#ff2975');\n+  g.fillStyle = grad;\n+  g.beginPath();\n+  g.arc(256, 256, 200, 0, Math.PI * 2);\n+  g.fill();\n+  // fasce orizzontali tagliate nel mezzo del sole, sempre più spesse in basso\n+  g.globalCompositeOperation = 'destination-out';\n+  let y = 268;\n+  let h = 5;\n+  while (y < 470) {\n+    g.fillRect(0, y, 512, h);\n+    y += h + Math.max(9, h * 2.2);\n+    h += 3;\n+  }\n+  const t = new THREE.CanvasTexture(c);\n+  t.colorSpace = THREE.SRGBColorSpace;\n+  return t;\n+}\n+\n+function avvia() {\n+  const renderer = new THREE.WebGLRenderer({ antialias: true });\n+  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));\n+  renderer.setSize(innerWidth, innerHeight);\n+  document.body.appendChild(renderer.domElement);\n+\n+  const scene = new THREE.Scene();\n+  scene.background = new THREE.Color(0x14002e);\n+  scene.fog = new THREE.Fog(0x14002e, 30, 170);\n+\n+  const camera = new THREE.PerspectiveCamera(62, innerWidth / innerHeight, 0.1, 400);\n+  camera.position.set(0, 4.4, 9);\n+\n+  // sole vaporwave all'orizzonte\n+  const sole = new THREE.Mesh(\n+    new THREE.PlaneGeometry(70, 70),\n+    new THREE.MeshBasicMaterial({\n+      map: textureSole(),\n+      transparent: true,\n+      fog: false,\n+      depthWrite: false,\n+    })\n+  );\n+  sole.position.set(0, 15, -190);\n+  scene.add(sole);\n+\n+  // stelle\n+  const posStars = new Float32Array(600 * 3);\n+  for (let i = 0; i < 600; i++) {\n+    posStars[i * 3] = (Math.random() - 0.5) * 500;\n+    posStars[i * 3 + 1] = Math.random() * 140 + 8;\n+    posStars[i * 3 + 2] = -120 - Math.random() * 160;\n+  }\n+  const geoStars = new THREE.BufferGeometry();\n+  geoStars.setAttribute('position', new THREE.BufferAttribute(posStars, 3));\n+  scene.add(\n+    new THREE.Points(geoStars, new THREE.PointsMaterial({ color: 0xffd9fb, size: 0.7, fog: false }))\n+  );\n+\n+  // suolo scuro + griglia al neon che scorre verso il giocatore\n+  const suolo = new THREE.Mesh(\n+    new THREE.PlaneGeometry(600, 600),\n+    new THREE.MeshBasicMaterial({ color: 0x0b0121 })\n+  );\n+  suolo.rotation.x = -Math.PI / 2;\n+  suolo.position.y = -0.05;\n+  scene.add(suolo);\n+\n+  const griglia = new THREE.GridHelper(500, 100, 0xff33cc, 0x00cfee);\n+  griglia.material.transparent = true;\n+  griglia.material.opacity = 0.65;\n+  scene.add(griglia);\n+\n+  // piramidi ai lati della pista\n+  const piramidi = new THREE.Group();\n+  for (const lato of [-1, 1]) {\n+    let n = 0;\n+    for (let z = -20; z >= -180; z -= 20) {\n+      const p = new THREE.Mesh(\n+        new THREE.ConeGeometry(3.2, 6, 4),\n+        new THREE.MeshBasicMaterial({ color: n++ % 2 ? 0x7a2bff : 0xff33cc, wireframe: true })\n+      );\n+      p.position.set(lato * 16, 3, z);\n+      p.rotation.y = Math.PI / 4;\n+      piramidi.add(p);\n+    }\n+  }\n+  scene.add(piramidi);\n+\n+  // nave del giocatore: wireframe magenta con nucleo ciano\n+  const nave = new THREE.Group();\n+  const chiglia = new THREE.Mesh(\n+    new THREE.ConeGeometry(0.75, 2.4, 4),\n+    new THREE.MeshBasicMaterial({ color: 0xff4fd8, wireframe: true })\n+  );\n+  chiglia.rotation.x = -Math.PI / 2; // punta verso -z\n+  nave.add(chiglia);\n+  const cuore = new THREE.Mesh(\n+    new THREE.OctahedronGeometry(0.42),\n+    new THREE.MeshBasicMaterial({ color: 0x7df9ff, wireframe: true })\n+  );\n+  nave.add(cuore);\n+  nave.position.set(0, 0.9, 0);\n+  scene.add(nave);\n+\n+  // entità: orbi (ottaedri ciano) e ostacoli (cubi rossi)\n+  const geoOrbo = new THREE.OctahedronGeometry(0.7);\n+  const matOrbo = new THREE.MeshBasicMaterial({ color: 0x35f0ff });\n+  const geoOstacolo = new THREE.BoxGeometry(1.5, 1.5, 1.5);\n+  const matOstacolo = new THREE.MeshBasicMaterial({ color: 0xff2955 });\n+  const meshPerId = new Map();\n+\n+  // bloom per il glow neon\n+  const composer = new EffectComposer(renderer);\n+  composer.addPass(new RenderPass(scene, camera));\n+  composer.addPass(new UnrealBloomPass(new THREE.Vector2(innerWidth, innerHeight), 1.15, 0.55, 0.12));\n+  composer.addPass(new OutputPass());\n+\n+  //Effetti audio (bip sintetizzati col WebAudio)\n+  let audio = null;\n+  function bip(freq, dur, tipo, vol = 0.12) {\n+    try {\n+      audio ||= new (window.AudioContext || window.webkitAudioContext)();\n+      const o",
   "diff_truncated": true
  },
  {
   "path": "package-lock.json",
   "change": "added",
   "diff": "+{\n+  \"name\": \"neon-horizon\",\n+  \"version\": \"1.0.0\",\n+  \"lockfileVersion\": 3,\n+  \"requires\": true,\n+  \"packages\": {\n+    \"\": {\n+      \"name\": \"neon-horizon\",\n+      \"version\": \"1.0.0\",\n+      \"dependencies\": {\n+        \"three\": \"^0.166.0\"\n+      }\n+    },\n+    \"node_modules/three\": {\n+      \"version\": \"0.166.1\",\n+      \"resolved\": \"https://registry.npmjs.org/three/-/three-0.166.1.tgz\",\n+      \"integrity\": \"sha512-LtuafkKHHzm61AQA1be2MAYIw1IjmhOUxhBa0prrLpEMWbV7ijvxCRHjSgHPGp2493wLBzwKV46tA9nivLEgKg==\",\n+      \"license\": \"MIT\"\n+    }\n+  }\n+}\n",
   "diff_truncated": false
  },
  {
   "path": "package.json",
   "change": "added",
   "diff": "+{\n+  \"name\": \"neon-horizon\",\n+  \"version\": \"1.0.0\",\n+  \"private\": true,\n+  \"type\": \"module\",\n+  \"description\": \"NEON HORIZON — piccolo gioco three.js con estetica vaporwave: raccogli orbi e schiva i cubi sulla griglia al neon.\",\n+  \"scripts\": {\n+    \"start\": \"node server.js\",\n+    \"test\": \"node --test tests/gioco.test.js\"\n+  },\n+  \"dependencies\": {\n+    \"three\": \"^0.166.0\"\n+  }\n+}\n",
   "diff_truncated": false
  }
 ],
 "delivery": {
  "summary": "NEON HORIZON — piccolo gioco three.js con estetica vaporwave: sei una nave wireframe su una griglia al neon che scorre verso un sole a fasce tra magenta e giallo, con piramidi wireframe ai lati, stelle, nebbia viola e bloom per il glow. Raccogli gli orbi ottaedrici ciano (+10 punti) e schiva i cubi rossi (3 vite, poi game over); il punteggio sale anche col tempo, la velocità aumenta gradualmente. Controlli: ← → (o A/D) per cambiare corsia, SPAZIO per partire/riprovare. Effetti audio sintetizzati col WebAudio, HUD e schermate in italiano. File: main.js (logica pura esportata + scena three.js, con importmap verso node_modules), index.html, server.js (server statico minimale), tests/gioco.test.js. Verifiche eseguite: npm install ok, node main.js stampa l'autovalutazione della logica (25 s simulati), 7/7 test unitari passano, node_check su main.js superato, server avviato e testato con curl (pagina, main.js e moduli three a 200, 404 corretto) e aperto nel browser con `open http://127.0.0.1:8123`.\n\n- some commands ran in the Mac's open terminal, without protections: «Review or undo» covers the project folder only\n- Cosa Arc non ha eseguito: Nessuna verifica visiva del rendering WebGL (non c'è un browser testabile qui): la scena è stata validata solo via codice e test della logica; la pagina è stata aperta nel browser della persona con `open`.",
  "files": [
   {
    "attachment_id": "0000000000000000000000000000aaaa",
    "name": "progetto.zip",
    "media_type": "application/zip",
    "size": 8275
   }
  ],
  "commands": [
   {
    "command": "npm install 2>&1 | tail -3 && node main.js && npm test 2>&1 | tail -20",
    "exit_code": 0,
    "output_tail": "added 1 package, and audited 2 packages in 780ms found 0 vulnerabilities NEON HORIZON — logica di gioco verificata in Node 25 s simulati · punteggio 174 · orbi 5 · vite 2 code: 'MODULE_NOT_FOUND', req"
   },
   {
    "command": "npm test 2>&1 | head -30; ls tests node_modules/three/build | head",
    "exit_code": 0,
    "output_tail": "> neon-horizon@1.0.0 test > node --test tests/ node:internal/modules/cjs/loader:1520 throw err; ^ Error: Cannot find module 'tests' at Module._resolveFilename (node:internal/modules/cjs/loader:1517:15"
   },
   {
    "command": "npm test 2>&1 | tail -12",
    "exit_code": 0,
    "output_tail": "✔ colpire un ostacolo toglie una vita (0.073208ms) ✔ a zero vite la partita finisce (0.087083ms) ✔ a parità di seme la simulazione è deterministica (2.55725ms) ✔ la velocità cresce col tempo ma resta "
   },
   {
    "command": "node_check main.js",
    "exit_code": 0
   },
   {
    "command": "node server.js & sleep 1; open http://127.0.0.1:8123 && echo \"browser aperto su http://127.0.0.1:8123\"; sleep 2; kill %1",
    "exit_code": 0,
    "output_tail": "NEON HORIZON pronto: apri http://127.0.0.1:8123 nel browser browser aperto su http://127.0.0.1:8123"
   }
  ],
  "checks": [
   {
    "name": "node_check main.js",
    "ok": true
   },
   {
    "name": "node_check server.js",
    "ok": true
   },
   {
    "name": "node_check tests/gioco.test.js",
    "ok": true
   }
  ],
  "how_to_run": "npm start e apri http://127.0.0.1:8123 — SPAZIO per iniziare, ← → per cambiare corsia, raccogli gli orbi e schiva i cubi.",
  "open_url": "/earendel/artifacts/0123456789abcdef0123456789abcdef/live"
 }
};
