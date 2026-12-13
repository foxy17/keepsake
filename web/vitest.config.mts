import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    projects: ['guest', 'admin'],
    coverage: {
      provider: 'v8',
      include: ['{admin,guest,shared}/src/**/*.{ts,tsx}'],
      exclude: ['**/generated/**', '**/*.test.*', '**/test-setup.ts', '**/mock.ts', '**/*.d.ts'],
      reporter: ['text-summary', 'json-summary', 'html'],
    },
  },
});
