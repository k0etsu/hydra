import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [vue()],

  // The app's version, for the update check (useUpdates.ts). npm sets
  // npm_package_version from package.json for every `npm run` script.
  // HYDRA_VERSION_OVERRIDE pretends to be another version, to try the
  // update notice in development.
  define: {
    __APP_VERSION__: JSON.stringify(process.env.HYDRA_VERSION_OVERRIDE || process.env.npm_package_version || "0.0.0"),
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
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
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
