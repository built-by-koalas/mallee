import { defineConfig } from "vite";
export default defineConfig({ root: import.meta.dirname, build: { outDir: "../trial-dist", emptyOutDir: true, assetsInlineLimit: 0, modulePreload: { polyfill: false } }, oxc: { jsx: { runtime: "automatic", importSource: "preact" } } });
