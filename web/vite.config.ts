// Plain object so `tsc` does not need Node's type package for this file.
// Vite validates the shape at startup; the workbench has no runtime deps.
export default {
  base: "/",
  build: {
    outDir: "dist",
    target: "es2022",
    sourcemap: false,
  },
  server: {
    proxy: {
      "/api": {
        target: "http://127.0.0.1:4400",
        changeOrigin: true,
      },
    },
  },
};
