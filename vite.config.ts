import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
// @ts-expect-error type error without @types/node package
import process from "node:process";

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

  // Keep Rust's errors on screen: `npm start` runs both.
  clearScreen: false,
  // Where development builds of the host look for the page (lib.rs).
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/host/**"] },
  },
}));
