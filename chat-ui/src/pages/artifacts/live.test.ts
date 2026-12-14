import { describe, expect, it, vi } from "vitest";
import { showLive } from "./live";

const closed = (url: string) => window.dispatchEvent(new CustomEvent("earendel:browser-closed", { detail: { url } }));

describe("the live preview's server", () => {
  it("stops when the view that shows it closes, even on a page inside it", () => {
    const stop = vi.fn(async () => undefined);
    showLive("http://127.0.0.1:52011/s3cret/index.html", stop);
    closed("http://127.0.0.1:52011/s3cret/about.html");
    expect(stop).toHaveBeenCalledOnce();
  });

  it("a replacing preview on the same port (a new secret prefix) is not stopped by the old view's close", () => {
    const first = vi.fn(async () => undefined);
    const second = vi.fn(async () => undefined);
    showLive("http://127.0.0.1:52011/old/index.html", first);
    showLive("http://127.0.0.1:52011/new/index.html", second);
    closed("http://127.0.0.1:52011/old/index.html");
    expect(second).not.toHaveBeenCalled();
    closed("http://127.0.0.1:52011/new/index.html");
    expect(second).toHaveBeenCalledOnce();
    expect(first).not.toHaveBeenCalled();
  });

  it("leaves other pages alone", () => {
    const stop = vi.fn(async () => undefined);
    showLive("http://127.0.0.1:52011/s3cret/index.html", stop);
    closed("https://example.com/s3cret/index.html");
    closed("not a url");
    expect(stop).not.toHaveBeenCalled();
  });
});
