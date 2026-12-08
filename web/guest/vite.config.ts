import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import preact from '@preact/preset-vite';
import { defineConfig } from 'vitest/config';

// `vite build` empties dist/; put back the committed placeholder that rust-embed needs.
const keepGitkeep = {
  name: 'keep-gitkeep',
  closeBundle() {
    writeFileSync(fileURLToPath(new URL('./dist/.gitkeep', import.meta.url)), '');
  },
};

export default defineConfig({
  base: '/_g/',
  plugins: [preact(), keepGitkeep],
  server: {
    proxy: {
      '^/e/[^/]+/api': { target: 'http://127.0.0.1:8470' },
    },
  },
  test: {
    environment: 'jsdom',
    globals: true,
    include: ['src/**/*.test.{ts,tsx}'],
    setupFiles: ['./src/test-setup.ts'],
  },
});
