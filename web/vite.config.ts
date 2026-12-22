import { defineConfig } from "vitest/config";

export default defineConfig({
  // Relative, so the built page works from any path, such as GitHub Pages.
  base: "./",
  build: { target: "es2022", chunkSizeWarningLimit: 1500 },
  test: { include: ["test/**/*.test.ts"] },
});
