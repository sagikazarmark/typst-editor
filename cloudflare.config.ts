import { defineConfig } from "cf/config";

export default defineConfig({
  worker: {
    name: "typst-editor",
    compatibilityDate: "2026-12-23",
    workersDev: true,
    previewUrls: true,
    assets: {
      notFoundHandling: "single-page-application",
    },
  },
});
