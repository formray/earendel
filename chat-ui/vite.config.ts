/// <reference types="vitest/config" />
import { readFileSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";
import babel from "@rolldown/plugin-babel";
import tailwindcss from "@tailwindcss/vite";
import react, { reactCompilerPreset } from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

// Development only. The UI talks to a running host (EARENDEL_HOST, default the app's 47321).
// The proxy rewrites Origin to the host's own, whatever its port (the host refuses other origins, chat-protocol §2);
// it never adds the token: the page asks the dev-only route below for it and authenticates
// with Bearer exactly as it does inside the shell.
const host = process.env.EARENDEL_HOST ?? "http://127.0.0.1:47321";
const tokenFile = process.env.EARENDEL_TOKEN_FILE;
// A host from before contract 1.1.0 accepts only 47321's origin whatever port it listens on.
const origin = process.env.EARENDEL_ORIGIN ?? new URL(host).origin;

function devToken(): Plugin {
  return {
    name: "earendel-dev-token",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/__earendel_dev/token", (_req, res) => {
        if (!tokenFile) {
          res.statusCode = 404;
          res.end("EARENDEL_TOKEN_FILE is not set");
          return;
        }
        res.setHeader("Content-Type", "text/plain");
        res.setHeader("Cache-Control", "no-store");
        res.end(readFileSync(tokenFile, "utf8").trim());
      });
    },
  };
}

export default defineConfig(({ command }) => ({
  // The host serves the built page at /earendel/chat/ (chat-protocol §2.1), also for /earendel/chat/c/<id>,
  // so asset paths must not be relative. The dev server serves it at its root.
  base: command === "build" ? "/earendel/chat/" : "/",
  plugins: [react(), babel({ presets: [reactCompilerPreset()] }), tailwindcss(), devToken()],
  resolve: {
    alias: {
      "@contract": fileURLToPath(new URL("../contract/chat/v1/index.ts", import.meta.url)),
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  server: {
    port: 5178,
    strictPort: true,
    fs: { allow: [".."] },
    proxy: {
      "/earendel": {
        target: host,
        changeOrigin: true,
        configure(proxy) {
          proxy.on("proxyReq", (req) => {
            if (req.getHeader("origin")) req.setHeader("origin", origin);
          });
        },
      },
    },
  },
  build: { outDir: "dist", sourcemap: true, chunkSizeWarningLimit: 1500 },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
  },
}));
