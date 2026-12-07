import type { GuestUploads } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { GuestApi } from '../api';
import type { SessionErrorHandler } from '../app';
import { createUploadQueue, uploadErrorMessage, type UploadItem, type UploadQueue } from '../lib/uploadQueue';
import './UploadSheet.css';

export interface UploadSheetProps {
  api: GuestApi;
  onClose: () => void;
  /** Errors every session route can return (as in the gallery); true when it was dealt with. */
  onSessionError: SessionErrorHandler;
}

const CLOSED = 'Adding photos has closed for this album.';

function itemText(item: UploadItem): string {
  switch (item.state) {
    case 'waiting':
      return 'Waiting';
    case 'sending':
      return item.total > 0 ? `${Math.min(100, Math.round((item.sent / item.total) * 100))}%` : 'Sending';
    case 'done':
      return 'Added';
    case 'failed':
      return item.error ?? 'Not added';
  }
}

/** The sheet where a guest picks photos to add to the album and watches them upload. */
export function UploadSheet({ api, onClose, onSessionError }: UploadSheetProps) {
  const [info, setInfo] = useState<GuestUploads | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [queue, setQueue] = useState<UploadQueue | null>(null);
  const [items, setItems] = useState<UploadItem[]>([]);
  const [stopped, setStopped] = useState(false);
  const sessionError = useRef(onSessionError);
  sessionError.current = onSessionError;

  useEffect(() => {
    let live = true;
    let unsubscribe = () => {};
    let made: UploadQueue | null = null;
    api.uploads().then(
      (i) => {
        if (!live) return;
        const q = createUploadQueue(api, { maxBytes: i.max_bytes, remaining: Math.max(0, i.limit - i.used), limit: i.limit });
        made = q;
        // Subscribed before the picker is on screen, so no change is missed.
        let seen: unknown = null;
        unsubscribe = q.subscribe(() => {
          setItems(q.items);
          setStopped(q.stopped !== null);
          // A refusal that ended the queue may be the session ending: the app takes the guest away then.
          if (q.stopped !== null && q.stopped !== seen) {
            seen = q.stopped;
            sessionError.current(q.stopped);
          }
        });
        setInfo(i);
        setQueue(q);
      },
      (e: unknown) => {
        if (live && !sessionError.current(e)) setError(uploadErrorMessage(e));
      },
    );
    return () => {
      live = false;
      unsubscribe();
      // Leaving the gallery: the photo on its way finishes, the rest are not sent.
      made?.cancel();
    };
  }, [api]);

  function close() {
    // The photo on its way finishes; the ones still waiting are not sent.
    queue?.cancel();
    onClose();
  }

  const added = items.filter((i) => i.state === 'done').length;
  const used = info ? info.used + added : 0;
  const busy = items.some((i) => i.state === 'waiting' || i.state === 'sending');
  const full = info !== null && used >= info.limit;

  return (
    <Dialog sheet title="Add your photos" onClose={close}>
      <div class="upload-sheet">
        {error && (
          <p class="upload-error" role="alert">
            {error}
          </p>
        )}
        {!info && !error && <p class="upload-note">Loading…</p>}
        {info && (
          <>
            <p class="upload-note" data-testid="upload-allowance">
              {used} of {info.limit} added. The host looks at each photo before it joins the album.
            </p>
            {!info.open ? (
              <p class="upload-error" data-testid="upload-closed">
                {CLOSED}
              </p>
            ) : (
              <label class={`btn btn-primary btn-block${full || stopped ? ' is-disabled' : ''}`}>
                Choose photos
                <input
                  type="file"
                  accept="image/jpeg,image/png"
                  multiple
                  class="visually-hidden"
                  data-testid="upload-file"
                  disabled={full || stopped}
                  onChange={(e) => {
                    const input = e.currentTarget;
                    const files = Array.from(input.files ?? []);
                    // Cleared, so choosing the same photo again still fires a change.
                    input.value = '';
                    if (files.length > 0) queue?.add(files);
                  }}
                />
              </label>
            )}
          </>
        )}
        {items.length > 0 && (
          <ul class="upload-list" aria-label="Your photos being added">
            {items.map((item) => (
              <li key={item.id} class={`upload-item ${item.state}`} data-testid="upload-item" data-state={item.state}>
                <span class="upload-name">{item.name}</span>
                <progress
                  max={item.total > 0 ? item.total : 1}
                  value={item.state === 'done' ? (item.total > 0 ? item.total : 1) : item.state === 'failed' ? 0 : item.sent}
                  aria-label={item.name}
                />
                <span class="upload-state" role={item.state === 'failed' ? 'alert' : undefined}>
                  {itemText(item)}
                </span>
              </li>
            ))}
          </ul>
        )}
        {busy && <p class="upload-note">Keep this page open until your photos are added.</p>}
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-block" data-testid="upload-done" onClick={close}>
            Done
          </button>
        </div>
      </div>
    </Dialog>
  );
}
