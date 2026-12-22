import { defineConfig } from "vite";

// The built files go into the program: few, with names that stay, and nothing inlined, for the content policy.
export default defineConfig({
  server: { host: "127.0.0.1", fs: { allow: [".", "../src/icons", "../desktop/icons"] } },
  build: {
    assetsInlineLimit: 0,
    modulePreload: false,
    rolldownOptions: { output: { entryFileNames: "app.js", chunkFileNames: "[name].js", assetFileNames: (file) => (file.names[0]?.endsWith(".css") ? "app.css" : "[name][extname]") } },
  },
});
