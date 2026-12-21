# Three.js r187 for offline browser pages

Earendel builds these classic scripts from the [official three 0.187.0 npm tarball](https://registry.npmjs.org/three/-/three-0.187.0.tgz). The corresponding [upstream commit](https://github.com/mrdoob/three.js/commit/7e89746a687bb88271253698fa108b1dd59825d0) is `7e89746a687bb88271253698fa108b1dd59825d0`. These IIFEs are local builds. Upstream distributes ES modules.

Load **one** script before the page code. Each assigns `globalThis.THREE` and includes the matching `THREE.OrbitControls` from `examples/jsm/controls/OrbitControls.js`. No modules, import map or separate controls script are needed. Do not mix these bundles with each other or r128.

| Script | Public API | Bytes |
| --- | --- | ---: |
| `three.min.js` | All 443 exports of `three` plus OrbitControls. Use `THREE.WebGLRenderer` with WebGL 2. | 803648 |
| `three.webgpu.min.js` | All 637 export names of `three/webgpu` plus OrbitControls. `THREE.TSL` exposes the full 819 exports of `three/tsl`. | 1229247 |

For WebGPU, await `renderer.init()` on a `new THREE.WebGPURenderer()` before drawing. Check `renderer.backend.isWebGPUBackend` if native WebGPU is required. WebGPU availability depends on the device, browser and secure context. A renderer fallback alone does not demonstrate WebGPU. The two builds share no runtime requirement beyond the browser. Resources the page itself requests, such as models and textures, still need local files.

## Provenance and reproduction

Three.js and OrbitControls are copyright © 2010–2026 three.js authors, MIT. The original LICENSE is copied from the package and its notice travels inside each script. The GPU module credits bryc for cyrb53 (2018, public domain). The core module credits Christer Ericson, *Real-Time Collision Detection*, section 5.1.5, for the closest-point algorithm. Rolldown is the local build tool (MIT, VoidZero Inc. & Contributors).

Use Node.js 24 (verified on 24.19.0), tar and the existing dependencies pinned by `chat-ui/package-lock.json`, including Rolldown 1.3.4. The builder checks the package version and SHA-512 before extracting any files, aliases the controls' `three` import to the selected renderer, resolves a single core, targets ES2020 and preserves names. It verifies the global exports against the official ES modules and rejects external imports or additional chunks. It runs offline and executes no dependency installation scripts.

The source archive has npm integrity `sha512-Qiu7R+Cmh8CstZsY1uJOSWnVlfo7ZtNLV7mF8Jltk3LB3AtDu9cRZlcnRKkAk8Y4z6KKw35z7Y7Urd7jWY8etA==`. From the repository root, point the script at an existing local copy of that tarball.

```sh
dir=host/crates/sandbox/assets/three-r187
archive=output/rc1/three-build/three-0.187.0.tgz
node "$dir/build.mjs" "$archive" --check
(cd "$dir" && shasum -a 256 -c SHA256SUMS)
```

Omit `--check` to regenerate the two scripts, LICENSE and SHA256SUMS. The check compares a fresh build byte for byte without replacing those files.

## Local verification

In separate nonpersistent WKWebViews on an M2 Max, each build rendered a rotating green box for 60 frames. OrbitControls moved the camera, and both backends returned RGBA (0, 255, 0, 255) at the center of the offscreen target. The WebGPU test used a TSL node material and confirmed the native backend. The only requests were the test HTML and its selected script on the isolated loopback origin. These checks cover representative rendering and controls, not every exported function or device.
