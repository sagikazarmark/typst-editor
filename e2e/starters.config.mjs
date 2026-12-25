import { defineConfig } from "@playwright/test";

const baseURL = "http://127.0.0.1:4205";
export default defineConfig({
  testMatch: "starters.mjs",
  outputDir: "test-results/starters",
  timeout: 60000,
  use: { baseURL, screenshot: "only-on-failure", serviceWorkers: "block" },
  webServer: {
    command: 'node serve.mjs "${BUNDLE:-../target/dx/typst-editor/release/web/public}" 4205',
    url: baseURL,
  },
});
