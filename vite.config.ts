import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  build: {
    target: "es2020",
    rollupOptions: {
      // Multi-page: chrome (index.html) + halaman awal tab (startpage.html).
      input: {
        main: "index.html",
        startpage: "startpage.html",
      },
    },
  },
});
