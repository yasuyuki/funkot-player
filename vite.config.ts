import { defineConfig, type Plugin } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// Every WebView this app runs in reads WOFF2. Fontsource also names a WOFF copy of each font,
// which would add 3.4 MB to the app.
const woff2Only: Plugin = {
  name: "woff2-only",
  enforce: "pre",
  transform(code, id) {
    if (!/@fontsource\/.*\.css$/.test(id)) return;
    return code.replace(/, url\([^)]+\.woff\) format\('woff'\)/g, "");
  },
};

export default defineConfig({
  plugins: [woff2Only, svelte()],

  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: ["es2021", "chrome105", "safari13"],
    sourcemap: false,
  },
});
