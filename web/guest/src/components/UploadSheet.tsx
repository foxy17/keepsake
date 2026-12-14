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
  /**
   * Where the queue lives between openings (the gallery holds it). Closing the sheet then leaves
   * the photos going, and opening it again shows the same queue. Without it the sheet keeps its
   * own queue and closing stops the photos still waiting.
   */
  holder?: { current: UploadQueue | null };
}

const CLOSED = 'Adding photos has closed for this album.';

/** What a row says about its file. */
export function itemText(item: UploadItem): string {
  switch (item.state) {
    case 'waiting':
      return 'Waiting';
    case 'sending':
      if (item.retrying) return 'Waiting for a turn';
      return item.total > 0 ? `${Math.min(100, Math.round((item.sent / item.total) * 100))}%` : 'Sending';
    case 'done':
      return 'Added';
    case 'failed':
      return item.error ?? 'Not added';
  }
}

/** The sheet where a guest picks photos to add to the album and watches them upload. */
export function UploadSheet({ api, onClose, onSessionError, holder }: UploadSheetProps) {
  const own = useRef<UploadQueue | null>(null);
  const slot = holder ?? own;
  const [info, setInfo] = useState<GuestUploads | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [queue, setQueue] = useState<UploadQueue | null>(slot.current);
  const [items, setItems] = useState<UploadItem[]>(slot.current?.items ?? []);
  // The refusal that stopped the queue while this sheet was open (an older one is not shown again).
  const [stop, setStop] = useState<unknown>(null);
  // Photos already added when the allowance was read: the server's count includes them.
  const [doneAtRead, setDoneAtRead] = useState(0);
  const sessionError = useRef(onSessionError);
  sessionError.current = onSessionError;

  useEffect(() => {
    let live = true;
    let unsubscribe = () => {};
    const watch = (q: UploadQueue) => {
      // A stop from before this opening was already dealt with.
      let reported = q.stopped;
      setQueue(q);
      setItems(q.items);
      unsubscribe = q.subscribe(() => {
        setItems(q.items);
        const now = q.stopped;
        if (now === null) {
          setStop(null);
        } else if (now !== reported) {
          reported = now;
          setStop(now);
          // A refusal that ended the queue may be the session ending: the app takes the guest away then.
          sessionError.current(now);
        }
      });
    };
    if (slot.current) watch(slot.current);
    api.uploads().then(
      (i) => {
        if (!live) return;
        const limits = { maxBytes: i.max_bytes, remaining: Math.max(0, i.limit - i.used), limit: i.limit };
        if (!slot.current) {
          slot.current = createUploadQueue(api, limits);
          // Subscribed before the picker is on screen, so no change is missed.
          watch(slot.current);
        } else {
          // A kept queue with nothing on its way takes the server's count now: the host may have
          // rejected some photos since a limit stop. Taken only when idle, so nothing counts twice.
          slot.current.setLimits(limits);
        }
        setDoneAtRead(slot.current.items.filter((it) => it.state === 'done').length);
        setInfo(i);
      },
      (e: unknown) => {
        if (live && !sessionError.current(e)) setError(uploadErrorMessage(e));
      },
    );
    return () => {
      live = false;
      unsubscribe();
      // A queue of the sheet's own: the photo on its way finishes, the rest are not sent.
      if (!holder) own.current?.cancel();
    };
  }, [api]);

  function close() {
    // Held by the gallery, the photos keep going; otherwise the ones still waiting are not sent.
    if (!holder) queue?.cancel();
    onClose();
  }

  const added = items.filter((i) => i.state === 'done').length;
  const used = info ? info.used + Math.max(0, added - doneAtRead) : 0;
  const busy = items.some((i) => i.state === 'waiting' || i.state === 'sending');
  const full = info !== null && used >= info.limit;
  const retryable = items.filter((i) => i.retryable).length;
  const failed = items.filter((i) => i.state === 'failed').length;
  // One line for screen readers: the refusal that stopped everything, else how many were refused.
  const alert =
    stop !== null ? uploadErrorMessage(stop) : failed > 0 ? (failed === 1 ? '1 photo was not added.' : `${failed} photos were not added.`) : '';

  return (
    <Dialog sheet title="Add your photos" onClose={close}>
      <div class="upload-sheet">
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
              <label class={`btn btn-primary btn-block${full || stop !== null ? ' is-disabled' : ''}`}>
                Choose photos
                <input
                  type="file"
                  accept="image/jpeg,image/png"
                  multiple
                  class="visually-hidden"
                  data-testid="upload-file"
                  disabled={full || stop !== null}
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
        <p class={stop !== null || error ? 'upload-error' : 'upload-note'} role="alert" data-testid="upload-alert" hidden={!alert && !error}>
          {error ?? alert}
        </p>
        {retryable > 0 && info?.open && !stop && (
          <button class="btn btn-primary btn-block" disabled={busy} onClick={() => queue?.retryFailed()}>
            Retry {retryable} {retryable === 1 ? 'photo' : 'photos'}
          </button>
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
                <span class="upload-state">{itemText(item)}</span>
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
