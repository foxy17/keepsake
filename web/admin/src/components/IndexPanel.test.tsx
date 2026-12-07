import type { IndexStatus, ModelsStatus } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { afterEach, describe, expect, it } from 'vitest';
import { App } from '../app';
import { mockAdminApi } from '../mock';
import { errorAdvice, notReadyReason, splitPath, statusDetail, statusLine } from './IndexPanel';
import { modelsHint, modelsText } from './ModelsBanner';

function status(partial: Partial<IndexStatus>): IndexStatus {
  return { state: 'idle', total: 0, done: 0, faces: 0, errors: 0, photos_per_sec: 0, eta_secs: null, message: null, ...partial };
}

const ev = { photo_count: 299, face_count: 368 };

afterEach(() => {
  cleanup();
  window.location.hash = '';
});

describe('index status copy', () => {
  it('counts files while checking and indexed photos when done', () => {
    const running = status({ state: 'running', total: 301, done: 83, faces: 120, eta_secs: 125 });
    expect(statusLine(running, ev)).toBe('83 of 301 files checked');
    expect(statusDetail(running)).toBe('120 faces found · 2 min 5 s left');
    expect(statusLine(status({ state: 'paused', total: 301, done: 83 }), ev)).toBe('Paused · 83 of 301 files checked');
    const done = status({ state: 'done', total: 301, done: 301, faces: 368, errors: 2 });
    expect(statusLine(done, ev)).toBe('Done · 299 photos indexed · 368 faces');
    expect(statusLine(done, ev, true)).toBe('Scan complete');
    expect(statusDetail(done)).toBeNull();
  });

  it('covers all-failed, zero-file and never-indexed folders', () => {
    expect(statusLine(status({ state: 'done', total: 5, done: 5, errors: 5 }), { photo_count: 0, face_count: 0 })).toBe(
      'Done · 0 photos indexed · 0 faces',
    );
    expect(statusLine(status({ state: 'done' }), { photo_count: 0, face_count: 0 })).toBe('Done · No photos found in this folder');
    expect(statusLine(status({}), { photo_count: 0, face_count: 0 })).toBe(
      'Not indexed yet. Start indexing to get the photos ready for guests.',
    );
  });

  it('gives recovery advice by error kind, generic when unknown', () => {
    expect(errorAdvice({ kind: 'heic_unavailable' })).toBe(
      "This installation can't read HEIC photos. Use a HEIC-enabled installation, then rescan the folder.",
    );
    const generic = "Keepsake couldn't read this file. Replace it with a complete copy, then choose Rescan folder.";
    expect(errorAdvice({ kind: 'unreadable' })).toBe(generic);
    expect(errorAdvice({})).toBe(generic);
  });

  it('splits a relative path into name and folder', () => {
    expect(splitPath('IMG_4198.HEIC')).toEqual({ name: 'IMG_4198.HEIC', folder: '' });
    expect(splitPath('reception/day 2/IMG_4198.HEIC')).toEqual({ name: 'IMG_4198.HEIC', folder: 'reception/day 2' });
  });
});

describe('face recognition startup copy', () => {
  const m = (partial: Partial<ModelsStatus>): ModelsStatus => ({ state: 'loading', files: [], provider: null, error: null, ...partial });

  it('separates preparing from the one-time download', () => {
    expect(modelsText(m({}))).toBe('Preparing face recognition. You can set up events while you wait.');
    expect(modelsHint(m({}))).toBeNull();
    const dl = m({ state: 'downloading', files: [{ name: 'a.onnx', done: 50_000_000, total: 277_000_000 }] });
    expect(modelsText(dl)).toBe('Downloading face recognition files… 50 / 277 MB');
    expect(modelsHint(dl)).toContain('happens once');
    expect(notReadyReason(m({}))).toBe('Face recognition is still getting ready.');
    expect(notReadyReason(m({ state: 'error' }))).toBe('Face recognition is unavailable. See the message above.');
  });
});

describe('skipped files', () => {
  it('leads with recovery, keeps diagnostics in technical details and exposes the disclosure state', async () => {
    const api = mockAdminApi({
      indexStatus: async () => status({ state: 'done', total: 301, done: 301, faces: 368, errors: 2 }),
      indexErrors: async () => [
        { rel_path: 'reception/IMG_4198.HEIC', message: 'No iloc box', ts: 1_765_000_000, kind: 'unreadable' },
        { rel_path: 'IMG_5000.HEIC', message: 'HEIC photo, but this build cannot read HEIC', ts: 1_765_000_000, kind: 'heic_unavailable' },
      ],
    });
    window.location.hash = '#/events/1';
    render(<App api={api} />);
    const toggle = await screen.findByTestId('index-errors-toggle');
    expect(toggle.textContent).toBe('2 files skipped');
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(toggle.getAttribute('aria-controls')).toBe('index-errors-panel');
    fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    const rows = await screen.findAllByTestId('index-error-row');
    expect(rows[0].querySelector('.index-error-name')?.textContent).toBe('IMG_4198.HEIC');
    expect(rows[0].querySelector('.index-error-folder')?.textContent).toBe('In reception');
    expect(rows[0].querySelector('.index-error-advice')?.textContent).toContain('Replace it with a complete copy');
    expect(rows[0].querySelector('details')?.textContent).toContain('No iloc box');
    expect(rows[1].querySelector('.index-error-advice')?.textContent).toContain("This installation can't read HEIC photos.");
    await waitFor(() => expect(screen.getByTestId('index-status').textContent).toBe('Done · 300 photos indexed · 368 faces'));
  });

  it('names the progress bar and omits a value while scanning', async () => {
    const api = mockAdminApi({ indexStatus: async () => status({ state: 'scanning', total: 40 }) });
    window.location.hash = '#/events/1';
    render(<App api={api} />);
    const bar = await screen.findByRole('progressbar', { name: 'Indexing photos' });
    expect(bar.hasAttribute('aria-valuenow')).toBe(false);
  });
});
