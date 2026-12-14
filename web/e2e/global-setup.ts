import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { createWriteStream, existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { FullConfig } from '@playwright/test';

/** Dashboard port; guests get PORT + 1. Fixed so the tests can name the URLs. */
export const PORT = 8480;

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..');
const assets = process.env.PF_ASSETS_DIR ? resolve(process.env.PF_ASSETS_DIR) : join(root, 'assets');
const targetDir = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, 'target');
const suffix = process.platform === 'win32' ? '.exe' : '';
const stateUrl = `http://127.0.0.1:${PORT}/admin/api/state`;

async function answers(url: string): Promise<boolean> {
  try {
    await fetch(url, { signal: AbortSignal.timeout(2000) });
    return true;
  } catch {
    return false;
  }
}

function tail(file: string, lines = 30): string {
  try {
    return readFileSync(file, 'utf8').split(/\r?\n/).slice(-lines).join('\n');
  } catch {
    return '(no server log)';
  }
}

async function stop(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise<void>((done) => child.once('exit', () => done()));
  child.kill();
  await Promise.race([exited, new Promise((r) => setTimeout(r, 10_000))]);
}

/**
 * Starts the release binary with a fresh data folder and the shared face models, waits until
 * the dashboard API answers, and returns the teardown that stops it and removes the folder.
 */
export default async function globalSetup(config: FullConfig): Promise<() => Promise<void>> {
  const sample = config.metadata.synthetic === true;
  const bin = join(targetDir, sample && !process.env.PF_E2E_EXE ? 'debug' : 'release');
  const exe = process.env.PF_E2E_EXE ?? join(bin, 'Keepsake' + suffix);
  if (!existsSync(exe)) throw new Error(`${exe} not found. Build it first: pwsh scripts/build.ps1`);
  if (!sample && !existsSync(join(assets, 'models'))) throw new Error(`No face models in ${join(assets, 'models')} (set PF_ASSETS_DIR).`);
  if (await answers(stateUrl)) {
    throw new Error(`Something is already listening on port ${PORT}. Stop it (an earlier run?) and try again.`);
  }

  const temp = mkdtempSync(join(tmpdir(), 'pf-e2e-'));
  const dataDir = sample ? join(temp, 'demo') : temp;
  if (sample) {
    execFileSync(join(bin, 'xtask' + suffix), ['sample-event', dataDir], { windowsHide: true });
    process.env.PF_SAMPLE_DIR = join(dataDir, 'sample');
  }
  const logFile = join(tmpdir(), 'photofinder-e2e-server.log');
  const log = createWriteStream(logFile);
  const args = ['--no-open', '--port', String(PORT), '--data-dir', dataDir, '--models-dir', join(assets, 'models')];
  if (sample) args.push('--gallery-only');
  const child = spawn(exe, args, { stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  child.stdout?.pipe(log);
  child.stderr?.pipe(log);
  let spawnError: Error | null = null;
  child.once('error', (e: Error) => (spawnError = e));

  const deadline = Date.now() + 60_000;
  for (;;) {
    if (spawnError) throw spawnError;
    if (child.exitCode !== null) {
      throw new Error(`photofinder exited with code ${child.exitCode} during startup. Log (${logFile}):\n${tail(logFile)}`);
    }
    try {
      const res = await fetch(stateUrl, { signal: AbortSignal.timeout(2000) });
      if (res.ok) break;
    } catch {
      // Not listening yet.
    }
    if (Date.now() > deadline) {
      await stop(child);
      throw new Error(`photofinder did not answer ${stateUrl} within 60 s. Log (${logFile}):\n${tail(logFile)}`);
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  console.log(`photofinder is up on ${PORT}/${PORT + 1} (data ${dataDir}, log ${logFile})`);

  return async () => {
    await stop(child);
    log.end();
    // SQLite can hold its files for a moment after the process ends on Windows.
    rmSync(temp, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  };
}
