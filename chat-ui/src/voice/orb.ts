/*
 * The call's orb (today's loader.js «Voice orb», final29, designed with the founder on 2026-11-04): a ring of
 * light in space colours, no disc, lying on the window in dark and light themes. One ring bends slowly in 3D;
 * the fan of colour is the same ring seen a moment earlier along its own path, 28 times (a long exposure), so
 * the shape moves as one body and never jumps. States are targets the ring springs to, never crossfades: idle
 * it leans back and breathes; listening it faces the person and opens; thinking it tilts, the fan widens and
 * turns violet; speaking it warms to amber. The voice drives an envelope (fast attack, slow release) and a
 * short pulse on each syllable. One fragment shader, 30 frames a second at most; Reduce Motion draws one
 * still frame per state.
 */

export type OrbState = "idle" | "listening" | "thinking" | "speaking";

type Shape = { fan: number; radius: number; tilt: number; lag: number; speed: number; warm: number; violet: number; glow: number };

// fan: how far the earlier rings spread; tilt: radians away from facing the person; speed: how fast the ring
// travels along its path; warm and violet: colour; glow: brightness.
export const TARGETS: Record<OrbState, Shape> = {
  idle: { fan: 0.8, radius: 0.62, tilt: 0.95, lag: 0.9, speed: 0.35, warm: 0.15, violet: 0.1, glow: 0.9 },
  listening: { fan: 0.55, radius: 0.66, tilt: 0.35, lag: 0.7, speed: 0.45, warm: 0.05, violet: 0, glow: 1.1 },
  thinking: { fan: 1.3, radius: 0.58, tilt: 1.05, lag: 1.7, speed: 1.0, warm: 0.1, violet: 1, glow: 1.05 },
  speaking: { fan: 0.7, radius: 0.65, tilt: 0.45, lag: 0.8, speed: 0.5, warm: 1, violet: 0.05, glow: 1.15 },
};

/** A critically damped spring: the ring eases into a new state and never overshoots or snaps. */
export function spring(value: number, velocity: number, goal: number, dt: number) {
  const w = 1.6;
  velocity += (w * w * (goal - value) - 2 * w * velocity) * dt;
  return { value: value + velocity * dt, velocity };
}

/** The voice envelope: rises in ≈35 ms, falls in ≈380 ms, like a heartbeat rather than a meter. */
export const envelope = (env: number, level: number, dt: number) => env + (level - env) * (1 - Math.exp(-dt / (level > env ? 0.035 : 0.38)));

const VS = "attribute vec2 aP; void main() { gl_Position = vec4(aP, 0.0, 1.0); }";
const FS = `precision highp float;
uniform vec2 uRes;
uniform float uT, uClk, uLag, uFan, uTilt, uR, uEnv, uKick, uWarm, uVio, uBr, uLight;
vec3 pal(float x) {
  vec3 c1 = vec3(0.3, 0.88, 1.0), c2 = vec3(0.08, 0.5, 1.0), c3 = vec3(0.32, 0.2, 1.0), c4 = vec3(1.0, 0.4, 0.1);
  return x < 0.3 ? mix(c1, c2, x / 0.3) : x < 0.65 ? mix(c2, c3, (x - 0.3) / 0.35) : mix(c3, c4, (x - 0.65) / 0.35);
}
void main() {
  vec2 p = (gl_FragCoord.xy / uRes) * 2.0 - 1.0; vec3 acc = vec3(0.0);
  for (int i = 0; i < 28; i++) {
    float fi = float(i) / 27.0; float tau = uClk - fi * uLag;
    float tl = uTilt + 0.3 * sin(0.53 * tau) + 0.18 * sin(0.31 * tau + 1.0) + fi * 0.55 * uFan;
    float ct = max(0.25, abs(cos(tl)));
    float rt = 0.7 * sin(0.23 * tau) + 0.35 * sin(0.41 * tau + 2.0) + fi * 0.4 * uFan;
    vec2 q = p - 0.035 * vec2(sin(0.37 * tau), cos(0.29 * tau));
    q = vec2(cos(rt) * q.x - sin(rt) * q.y, sin(rt) * q.x + cos(rt) * q.y);
    vec2 e = vec2(q.x, q.y / ct); float l = max(length(e), 1e-3); float th = atan(e.y, e.x);
    float R = uR * (1.0 - fi * 0.1 * uFan) * (1.0 + 0.06 * sin(2.0 * th + 0.7 * tau) + 0.04 * sin(3.0 * th - 0.5 * tau + 1.0))
      + (uEnv * 0.05 + uKick * 0.035) * sin(4.0 * th - uT * 5.0 + fi * 2.0);
    vec2 g = vec2(e.x, e.y / ct) / l; float d = (l - R) / max(length(g), 1e-3);
    float w = 0.005 + 0.008 * fi; float line = exp(-d * d / (w * w)); float halo = exp(-abs(d) * 22.0) * 0.08;
    vec3 col = pal(fi); float side = 0.5 + 0.5 * cos(th + 2.3);
    col = mix(col, vec3(1.0, 0.48, 0.14), side * side * (0.25 + 0.6 * uWarm) * fi);
    col = mix(col, vec3(0.66, 0.36, 1.0), uVio * 0.55 * (0.5 + 0.5 * sin(th * 2.0 + tau * 0.3)));
    col = mix(col, vec3(1.0, 0.62, 0.25), uWarm * 0.3);
    acc += col * (line + halo) * (0.35 + 0.65 * pow(1.0 - fi, 1.5)) * (0.72 + 0.28 * sin(th));
  }
  acc *= uBr * 0.42 * (1.0 + uEnv * 0.6 + uKick * 0.5);
  vec3 c = 1.0 - exp(-acc * 1.3); float a = max(c.r, max(c.g, c.b));
  if (uLight > 0.5) { float k = clamp(a * 1.1, 0.0, 1.0); gl_FragColor = vec4((c / max(a, 1e-3)) * vec3(0.42, 0.5, 0.82) * k, k); }
  else gl_FragColor = vec4(c, a);
}`;

const NAMES = ["uRes", "uT", "uClk", "uLag", "uFan", "uTilt", "uR", "uEnv", "uKick", "uWarm", "uVio", "uBr", "uLight"] as const;

export type Orb = {
  /** One step: `mic` and `out` as rms (0…1); false when nothing was drawn. */
  step(state: OrbState, mic: number, out: number, stamp: number, light: boolean): boolean;
};

/** The orb on a canvas, or null where WebGL is not there (the call works without it). */
export function makeOrb(canvas: HTMLCanvasElement, still: boolean): Orb | null {
  const gl = canvas.getContext("webgl", { alpha: true, antialias: false, premultipliedAlpha: true });
  if (!gl) return null;
  const compile = (type: number, src: string) => {
    const s = gl.createShader(type)!;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? "shader");
    return s;
  };
  const prog = gl.createProgram();
  gl.attachShader(prog, compile(gl.VERTEX_SHADER, VS));
  gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, FS));
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(prog) ?? "program");
  gl.useProgram(prog);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  const at = gl.getAttribLocation(prog, "aP");
  gl.enableVertexAttribArray(at);
  gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0);
  const U = Object.fromEntries(NAMES.map((n) => [n, gl.getUniformLocation(prog, n)])) as Record<(typeof NAMES)[number], WebGLUniformLocation | null>;

  const now: Shape = { ...TARGETS.idle };
  const vel: Shape = { fan: 0, radius: 0, tilt: 0, lag: 0, speed: 0, warm: 0, violet: 0, glow: 0 };
  const keys = Object.keys(now) as (keyof Shape)[];
  let env = 0;
  let kick = 0;
  let heard = 0;
  let clock = 7;
  let time = 0;
  let last = 0;
  let drawn = "";
  const dpr = Math.min(window.devicePixelRatio || 1, 2);

  const draw = (light: boolean) => {
    const w = Math.max(1, Math.round(canvas.clientWidth * dpr));
    const h = Math.max(1, Math.round(canvas.clientHeight * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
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
  };

  return {
    step(state, mic, out, stamp, light) {
      const goal = TARGETS[state];
      if (still) {
        const key = `${state}:${light}`;
        if (key === drawn) return false;
        for (const k of keys) {
          now[k] = goal[k];
          vel[k] = 0;
        }
        drawn = key;
        draw(light);
        return true;
      }
      if (stamp - last < 32) return false;
      const dt = Math.min(0.05, (stamp - (last || stamp)) / 1000);
      last = stamp;
      time += dt;
      for (const k of keys) {
        const s = spring(now[k], vel[k], goal[k], dt);
        now[k] = s.value;
        vel[k] = s.velocity;
      }
      // rms of a voice is ≈ 0.01–0.2: a square root makes a quiet voice visible.
      const raw = state === "speaking" ? out : state === "listening" ? mic : 0;
      const level = Math.min(1, Math.sqrt(raw) * 1.6);
      env = envelope(env, level, dt);
      kick = Math.max(kick * Math.exp(-dt / 0.18), Math.max(0, level - heard) * 1.3);
      heard = level;
      clock += dt * now.speed * (1 + env * 0.8);
      draw(light);
      return true;
    },
  };
}
