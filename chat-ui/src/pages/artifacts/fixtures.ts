import type { Artifact } from "./api";

/** One delivered file as the host lists it, for tests. */
export const artifact = (over: Partial<Artifact> = {}): Artifact => ({
  id: "0123456789abcdef0123456789abcdef",
  name: "index.html",
  relative: "site/index.html",
  kind: "web",
  preview: "html",
  size: 3800,
  modified: 1_764_460_800,
  path: "/Users/p/Projects/site/index.html",
  project: "site",
  project_path: "/Users/p/Projects/site",
  chat_id: "c1",
  chat_title: "Landing page",
  verification: { verified: true, label: "Verified", detail: "" },
  ...over,
});
