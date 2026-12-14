import { afterEach, describe, expect, it, vi } from "vitest";
import { FRAGMENT } from "./shader";
import { SkyRenderer, type Frames } from "./sky";

/** A WebGL context that records what the renderer asks of it; `compiles: false` refuses the shader. */
function fakeGl(compiles = true) {
  const uniforms: Record<string, number[]> = {};
  const sources: string[] = [];
  let draws = 0;
  const gl = new Proxy(
    {
      COMPILE_STATUS: 1,
      LINK_STATUS: 2,
      shaderSource: (_: unknown, s: string) => void sources.push(s),
      getShaderParameter: () => compiles,
      getUniformLocation: (_: unknown, name: string) => name,
      uniform1f: (name: string, v: number) => void (uniforms[name] = [v]),
      uniform2f: (name: string, a: number, b: number) => void (uniforms[name] = [a, b]),
      drawArrays: () => void draws++,
    } as Record<string, unknown>,
    { get: (t, k: string) => (k in t ? t[k] : () => ({})) },
  );
  return { gl, uniforms, sources, draws: () => draws };
}

function frames() {
  let next: FrameRequestCallback | null = null;
  const f: Frames & { step: (now: number) => void; pending: () => boolean } = {
    request: (cb) => ((next = cb), 1),
    cancel: () => void (next = null),
    step: (now) => {
      const cb = next;
      next = null;
      cb?.(now);
    },
    pending: () => next !== null,
  };
  return f;
}

function canvases(gl: unknown) {
  const canvas = document.createElement("canvas");
  const previous = document.createElement("canvas");
  canvas.getContext = vi.fn(() => gl) as unknown as HTMLCanvasElement["getContext"];
  const copy = { drawImage: vi.fn(), clearRect: vi.fn() };
  previous.getContext = vi.fn(() => copy) as unknown as HTMLCanvasElement["getContext"];
  return { canvas, previous, copy };
}

afterEach(() => vi.useRealTimers());

describe("the sky renderer", () => {
  it("draws the approved shader with the chosen sky's variant", () => {
    const g = fakeGl();
    const { canvas, previous } = canvases(g.gl);
    const sky = new SkyRenderer(canvas, previous, "polvere", frames());
    expect(sky.available).toBe(true);
    expect(g.sources).toContain(FRAGMENT);
    expect(g.uniforms.variant).toEqual([2]);
    expect(g.uniforms.time).toEqual([12]);
    expect(FRAGMENT).not.toContain("variant<1.5");
  });

  it("without WebGL, or with a shader that does not compile, there is no renderer", () => {
    expect(new SkyRenderer(canvases(null).canvas, canvases(null).previous, "nebulosa", frames()).available).toBe(false);
    const g = fakeGl(false);
    const { canvas, previous } = canvases(g.gl);
    expect(new SkyRenderer(canvas, previous, "nebulosa", frames()).available).toBe(false);
  });

  it("moves at 24 frames a second with a time step of at most 0.1 s, and stops when told", () => {
    const g = fakeGl();
    const f = frames();
    const { canvas, previous } = canvases(g.gl);
    const sky = new SkyRenderer(canvas, previous, "nebulosa", f);
    sky.setRunning(true);
    f.step(1000);
    const first = g.draws();
    f.step(1010); // within the same 1/24 s: no frame
    expect(g.draws()).toBe(first);
    f.step(1050);
    expect(g.uniforms.time?.[0]).toBeCloseTo(12.05, 5);
    f.step(5000); // a long gap (a hidden tab): the clock moves 0.1 s
    expect(g.uniforms.time?.[0]).toBeCloseTo(12.15, 5);
    sky.setRunning(false);
    expect(f.pending()).toBe(false);
  });

  it("a switch crossfades from a copy of the last frame; with no fade it changes at once", () => {
    vi.useFakeTimers();
    const g = fakeGl();
    const { canvas, previous, copy } = canvases(g.gl);
    const sky = new SkyRenderer(canvas, previous, "nebulosa", frames());
    sky.setSky("polvere", true);
    expect(copy.drawImage).toHaveBeenCalledWith(canvas, 0, 0);
    expect(previous.style.transition).toBe("opacity var(--motion-reveal) var(--ease-out-soft)");
    expect(previous.style.opacity).toBe("0");
    expect(g.uniforms.variant).toEqual([2]);
    vi.advanceTimersByTime(749);
    expect(copy.clearRect).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(copy.clearRect).toHaveBeenCalled();
    sky.setSky("nebulosa", false);
    expect(previous.style.transition).toBe("none");
    expect(copy.drawImage).toHaveBeenCalledTimes(1);
    expect(g.uniforms.variant).toEqual([0]);
  });

  it("a lost graphics context falls back and says so", () => {
    const g = fakeGl();
    const onChange = vi.fn();
    const { canvas, previous } = canvases(g.gl);
    const sky = new SkyRenderer(canvas, previous, "nebulosa", frames(), onChange);
    canvas.dispatchEvent(new Event("webglcontextlost", { cancelable: true }));
    expect(sky.available).toBe(false);
    expect(onChange).toHaveBeenCalledWith(false);
    canvas.dispatchEvent(new Event("webglcontextrestored"));
    expect(onChange).toHaveBeenLastCalledWith(true);
  });
});
