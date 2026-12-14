import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './sample',
  metadata: { synthetic: true },
  globalSetup: './global-setup.ts',
  workers: 1,
  retries: 0,
  timeout: 60_000,
  use: { baseURL: 'http://127.0.0.1:8481', viewport: { width: 320, height: 720 }, hasTouch: true },
});
