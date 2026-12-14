import { tokenMs } from "@/kit/Collapse";
import { SKIES, type Sky } from "./motion";
import { FRAGMENT, VERTEX } from "./shader";

export type Frames = { request: (cb: FrameRequestCallback) => number; cancel: (id: number) => void };

const BROWSER_FRAMES: Frames = { request: (cb) => requestAnimationFrame(cb), cancel: (id) => cancelAnimationFrame(id) };
/** The prototype's limits: 24 frames a second, a time step of at most 0.1 s, a drawable of at most 1000 × 760 scaled up by the page. */
const FRAME_MS = 1000 / 24;
const MAX_STEP_S = 0.1;
const MAX_WIDTH = 1000;
const MAX_HEIGHT = 760;
/** The prototype starts its clock here, so the first frame is already a sky. */
const START_S = 12;
/** The old sky's copy is cleared just after its fade, the app's --motion-reveal (docs/0.6.0/ui-foundation.md «Motion»). */
const clearAfter = () => tokenMs("--motion-reveal", 700) + 50;

/**
 * Draws the approved sky on a canvas with WebGL, as the design snapshot does: one fragment shader,
 * a crossfade through a copy of the last frame on a second canvas. It knows nothing about setup.
 * Without WebGL, or if the shader does not compile, `available` is false and the page keeps its
 * static gradient.
 */
export class SkyRenderer {
  private gl: WebGLRenderingContext | null = null;
  private program: WebGLProgram | null = null;
  private frame = 0;
  private last = 0;
  private lastPaint = 0;
  private elapsed = START_S;
  private run = false;
  private fadeTimer: ReturnType<typeof setTimeout> | null = null;
  private readonly lost = (e: Event) => {
    e.preventDefault();
    this.gl = null;
    this.stop();
    this.onChange?.(false);
  };
  private readonly restored = () => {
    this.start();
    this.onChange?.(this.available);
    this.setRunning(this.run);
  };

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly previous: HTMLCanvasElement,
    private sky: Sky,
    private readonly frames: Frames = BROWSER_FRAMES,
    /** Told when the renderer is lost or comes back. */
    private readonly onChange?: (available: boolean) => void,
  ) {
    this.start();
    canvas.addEventListener("webglcontextlost", this.lost);
    canvas.addEventListener("webglcontextrestored", this.restored);
  }

  get available() {
    return this.gl !== null;
  }

  private start() {
    try {
      const gl = this.canvas.getContext("webgl", { alpha: false, antialias: false, powerPreference: "low-power" });
      if (!gl) return;
      const program = gl.createProgram();
      const shader = (type: number, source: string) => {
        const s = gl.createShader(type);
        if (!s) throw new Error("no shader");
        gl.shaderSource(s, source);
        gl.compileShader(s);
        if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error("shader not compiled");
        return s;
      };
      gl.attachShader(program, shader(gl.VERTEX_SHADER, VERTEX));
      gl.attachShader(program, shader(gl.FRAGMENT_SHADER, FRAGMENT));
      gl.linkProgram(program);
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error("program not linked");
      gl.useProgram(program);
      gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]), gl.STATIC_DRAW);
      const attr = gl.getAttribLocation(program, "a");
      gl.enableVertexAttribArray(attr);
      gl.vertexAttribPointer(attr, 2, gl.FLOAT, false, 0, 0);
      this.gl = gl;
      this.program = program;
      this.resize();
    } catch {
      this.gl = null;
    }
  }

  /** Follows the canvas's size on the page, drawn at most at 1000 × 760. */
  resize() {
    const gl = this.gl;
    if (!gl) return;
    const rect = this.canvas.getBoundingClientRect();
    const scale = Math.min(1, MAX_WIDTH / rect.width, MAX_HEIGHT / rect.height);
    this.canvas.width = Math.max(1, Math.round(rect.width * scale));
    this.canvas.height = Math.max(1, Math.round(rect.height * scale));
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    this.draw();
  }

  private draw() {
    const gl = this.gl;
    if (!gl || !this.program) return;
    gl.uniform2f(gl.getUniformLocation(this.program, "resolution"), this.canvas.width, this.canvas.height);
    gl.uniform1f(gl.getUniformLocation(this.program, "time"), this.elapsed);
    gl.uniform1f(gl.getUniformLocation(this.program, "variant"), SKIES[this.sky].variant);
    gl.drawArrays(gl.TRIANGLES, 0, 6);
  }

  private readonly tick = (now: number) => {
    this.frame = 0;
    if (!this.run || !this.gl) return;
    if (!this.lastPaint || now - this.lastPaint >= FRAME_MS) {
      if (this.last) this.elapsed += Math.min((now - this.last) / 1000, MAX_STEP_S);
      this.last = now;
      this.lastPaint = now;
      this.draw();
    }
    this.frame = this.frames.request(this.tick);
  };

  private stop() {
    if (this.frame) this.frames.cancel(this.frame);
    this.frame = 0;
    this.last = 0;
    this.lastPaint = 0;
  }

  /** Moving (24 frames a second) or one still frame. */
  setRunning(run: boolean) {
    this.run = run;
    this.stop();
    if (run && this.gl) this.frame = this.frames.request(this.tick);
    else this.draw();
  }

  /** Another sky: through a crossfade from a copy of the last frame when `fade`, or at once. */
  setSky(sky: Sky, fade: boolean) {
    if (sky === this.sky) return;
    const style = this.previous.style;
    if (fade && this.gl) {
      this.draw();
      this.previous.width = this.canvas.width;
      this.previous.height = this.canvas.height;
      this.previous.getContext("2d")?.drawImage(this.canvas, 0, 0);
      if (this.fadeTimer) clearTimeout(this.fadeTimer);
      style.transition = "none";
      style.opacity = "1";
      void this.previous.offsetWidth;
      style.transition = "opacity var(--motion-reveal) var(--ease-out-soft)";
      style.opacity = "0";
      this.fadeTimer = setTimeout(() => {
        this.previous.getContext("2d")?.clearRect(0, 0, this.previous.width, this.previous.height);
        this.fadeTimer = null;
      }, clearAfter());
    } else {
      style.transition = "none";
      style.opacity = "0";
    }
    this.sky = sky;
    this.draw();
  }

  destroy() {
    this.stop();
    this.run = false;
    if (this.fadeTimer) clearTimeout(this.fadeTimer);
    this.canvas.removeEventListener("webglcontextlost", this.lost);
    this.canvas.removeEventListener("webglcontextrestored", this.restored);
  }
}
