import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:4206";
export default defineConfig({
  testDir: "./interactions",
  testMatch: "*.mjs",
  outputDir: "test-results/interactions",
  timeout: 90000,
  expect: { timeout: 10000 },
  workers: 1, // The native clipboard is shared.
  use: {
    baseURL, viewport: { width: 1280, height: 820 },
    screenshot: "only-on-failure", serviceWorkers: "block",
    actionTimeout: 15000,
  },
  projects: ["chromium", "firefox", "webkit"].map((browserName) => ({
    name: browserName,
    use: { browserName },
    testIgnore: browserName === "chromium" ? "support.mjs" : ["support.mjs", "pdf.mjs"],
  })),
  webServer: {
    command: 'node serve.mjs "${BUNDLE:-../target/dx/typst-editor/release/web/public}" 4206',
    url: baseURL,
  },
});
