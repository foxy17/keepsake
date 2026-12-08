// Preact schedules effects with requestAnimationFrame plus a 35 ms setTimeout fallback, and
// the fallback calls cancelAnimationFrame. If a test file ends with that timeout still
// pending, it fires after Vitest has torn down jsdom and throws "cancelAnimationFrame is not
// defined" as an unhandled error, failing the run even though every test passed (seen on
// slower CI runners). Let pending effect timers run before the environment goes away.
afterAll(async () => {
  vi.useRealTimers();
  await new Promise((resolve) => setTimeout(resolve, 60));
});
