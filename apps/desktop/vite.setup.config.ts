import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// The Windows setup's page (`setup/`), built on its own into `dist-setup/` for
// `setup/src-tauri`, so that the app's bundle has nothing of it. It takes the
// app's stylesheet, fonts and components from `src/`, which is what makes it
// look like the app rather than like an imitation of it.
//
// `npm run dev:setup` serves it on 1421, the setup crate's `devUrl`, and a
// browser pointed there draws the first screen without Tauri behind it.
export default defineConfig({
  root: "setup",
  publicDir: false,
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1421,
    strictPort: true,
    // `src/` and the icon are outside the root.
    fs: { allow: [".."] },
    // See vite.config.ts: never watch a cargo target directory.
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    outDir: "../dist-setup",
    emptyOutDir: true,
  },
});
