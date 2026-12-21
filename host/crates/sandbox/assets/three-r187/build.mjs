// Rebuild offline from a verified npm tarball. No npm installation or lifecycle scripts.
import { readFileSync, writeFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { runInNewContext } from 'node:vm';
import assert from 'node:assert/strict';

const dest = fileURLToPath(new URL('.', import.meta.url));
const root = resolve(dest, '../../../../..');
const ui = join(root, 'chat-ui');
const scratch = join(root, 'output/rc1/three-build');
const hash = (bytes, algorithm='sha256', encoding='hex') => createHash(algorithm).update(bytes).digest(encoding);
const integrity = 'Qiu7R+Cmh8CstZsY1uJOSWnVlfo7ZtNLV7mF8Jltk3LB3AtDu9cRZlcnRKkAk8Y4z6KKw35z7Y7Urd7jWY8etA==';
const archive = readFileSync(resolve(process.argv[2] || join(scratch, 'three-0.187.0.tgz')));
assert.equal(hash(archive, 'sha512', 'base64'), integrity, 'unexpected Three.js tarball');
const json = path => JSON.parse(readFileSync(path, 'utf8'));
const bundler = join(ui, 'node_modules/rolldown');
assert.equal(json(join(ui,'package-lock.json')).packages['node_modules/rolldown'].version, '1.3.4');
assert.equal(json(join(bundler,'package.json')).version, '1.3.4');
process.env.RAYON_NUM_THREADS = '2';
const { rolldown } = await import(pathToFileURL(join(bundler,'dist/index.mjs')));
mkdirSync(scratch, {recursive:true});
const temp = mkdtempSync(join(scratch,'r187-'));
try {
  execFileSync('tar', ['-xzf','-','-C',temp], {input:archive});
  const pkg = join(temp,'package');
  assert.equal(json(join(pkg,'package.json')).version, '0.187.0');
  const license = readFileSync(join(pkg,'LICENSE'), 'utf8');
  const files = new Map([['LICENSE',license]]);
  for (const gpu of [false,true]) {
    const name = gpu ? 'three.webgpu.min.js' : 'three.min.js';
    const entry = join(temp,'entry.mjs');
    const renderer = gpu ? 'three.webgpu.js' : 'three.module.js';
    writeFileSync(entry, [
      "import * as THREE from 'three';",
      "import { OrbitControls } from './package/examples/jsm/controls/OrbitControls.js';",
      gpu ? "import * as TSL from './package/build/three.tsl.js';" : '',
      'globalThis.THREE = { ...THREE, OrbitControls' + (gpu ? ', TSL' : '') + ' };',
    ].join('\n'));
    const build = await rolldown({
      input: entry, cwd: temp, transform: {target:'es2020'},
      plugins: [{name:'one-renderer', resolveId(id) {if (id === 'three') return join(pkg,'build',renderer);}}],
      onwarn(warning) {throw new Error(warning.message);},
    });
    try {
      const {output} = await build.generate({
        format:'iife', minify:true, keepNames:true,
        banner:'/*! Three.js r187 + OrbitControls\n' + license.trimEnd() + '\n*/',
      });
      assert.equal(output.length,1);
      const [chunk] = output;
      assert.equal(chunk.type,'chunk');
      assert.deepEqual(chunk.imports,[]);
      assert.deepEqual(chunk.dynamicImports,[]);
      const paths = Object.keys(chunk.modules);
      assert.equal(paths.filter(p=>p.endsWith('/three.core.js')).length,1);
      assert.equal(paths.filter(p=>p.endsWith('/three.module.js')).length,gpu?0:1);
      assert(!chunk.code.includes(temp));
      assert(!/<\/script|\bimport\s*\(|import\.meta/i.test(chunk.code));
      const context = {};
      runInNewContext(chunk.code,context);
      const api = context.THREE;
      const keys = obj => Object.keys(obj).sort();
      const upstream = await import(pathToFileURL(join(pkg,'build',renderer)));
      assert.deepEqual(keys(api), [...keys(upstream),'OrbitControls'].sort());
      assert.equal(api.REVISION,'187');
      assert(api.OrbitControls.prototype instanceof api.Controls);
      if (gpu) {
        const tsl = await import(pathToFileURL(join(pkg,'build/three.tsl.js')));
        assert.deepEqual(keys(api.TSL),keys(tsl));
      }
      files.set(name,chunk.code);
      console.log(name,Buffer.byteLength(chunk.code),paths.map(p=>p.slice(temp.length+1)));
    } finally { await build.close(); }
  }
  files.set('SHA256SUMS',[...files].map(([name,bytes])=>hash(bytes)+'  '+name+'\n').join(''));
  for (const [name,bytes] of files) {
    if (process.argv.includes('--check')) assert.equal(readFileSync(join(dest,name),'utf8')===bytes,true,name+' differs');
    else writeFileSync(join(dest,name),bytes);
  }
} finally {
  rmSync(temp,{recursive:true,force:true});
}
