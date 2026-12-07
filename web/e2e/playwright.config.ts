import { defineConfig } from '@playwright/test';

/**
 * Browser end-to-end smoke test against the real release binary.
 *
 *   npm --prefix web/e2e test               every test except the public-link (tunnel) one
 *   npm --prefix web/e2e run test:tunnel    only the public-link test (needs internet)
 *
 * global-setup.ts starts target/release/photofinder.exe on ports 8480 (dashboard) and
 * 8481 (guests) with a fresh data folder and stops it afterwards. Build it first with
 * `pwsh scripts/build.ps1`.
 */
export default defineConfig({
  testDir: './tests',
  globalSetup: './global-setup.ts',
  // One server, one shared story (admin sets up, guest uses it, admin sees it): strictly serial.
  workers: 1,
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: [['list']],
  use: {
    trace: 'retain-on-failure',
    actionTimeout: 15_000,
  },
  projects: [
    {
      name: 'chromium',
      use: {
        browserName: 'chromium',
        // A fake camera, so the guest selfie screen shows its camera layout as on a phone.
        launchOptions: { args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] },
      },
    },
  ],
});
