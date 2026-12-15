import { Dialog } from '@photofinder/shared/navigation';
import { useState } from 'preact/hooks';
import { errorText, type FolderListing, useApi } from '../api';

export function BrowseFolder({ value, onPick }: { value: string; onPick: (path: string) => void }) {
  const { pickFolder, folders } = useApi();
  const [open, setOpen] = useState(false);
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const parent = listing?.parent;
  if (!folders && !pickFolder) return null;

  async function browse(path?: string, native = false) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      if (native && pickFolder) {
        const selected = await pickFolder();
        if (selected) onPick(selected);
      } else if (folders) {
        if (!open) setListing(null);
        setOpen(true);
        setListing(await folders(path));
      }
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <div class="row">
        {folders && <button class="btn" type="button" disabled={busy} onClick={() => browse(cleanPath(value) || undefined)}>Browse folders…</button>}
        {pickFolder && <button class="btn" type="button" disabled={busy} onClick={() => browse(undefined, true)}>
          {busy && !open ? 'Choosing folder…' : 'Windows picker…'}
        </button>}
      </div>
      {!open && error && <p class="error" role="alert">{error}</p>}
      {open && <Dialog title="Choose a photo folder" onClose={() => setOpen(false)}>
        <div class="row">
          <button class="btn" type="button" disabled={busy} onClick={() => browse()}>Home</button>
          {parent && <button class="btn" type="button" disabled={busy} onClick={() => browse(parent)}>Up</button>}
          {listing?.drives.map((drive) => <button class="btn" key={drive} type="button" disabled={busy} onClick={() => browse(drive)}>{drive}</button>)}
        </div>
        {error && <p class="error" role="alert">{error}</p>}
        {busy && <p role="status">Opening folder…</p>}
        {listing && <>
          <p class="mono" style={{ overflowWrap: 'anywhere' }}>{listing.path}</p>
          <div key={listing.path} style={{ display: 'grid', gap: '4px', maxHeight: '40vh', overflow: 'auto' }}>
            {listing.folders.map((path) => <button key={path} class="btn" type="button" disabled={busy}
              style={{ justifyContent: 'start', overflowWrap: 'anywhere', whiteSpace: 'normal' }}
              onClick={() => browse(path)}>{path.slice(listing.path.length).replace(/^[/\\]/, '')}</button>)}
            {!listing.folders.length && <p class="muted">No subfolders</p>}
          </div>
        </>}
        <div class="dialog-actions">
          <button class="btn" type="button" onClick={() => setOpen(false)}>Cancel</button>
          {listing && <button class="btn primary" type="button" disabled={busy} onClick={() => {
            onPick(listing.path);
            setOpen(false);
          }}>Use this folder</button>}
        </div>
      </Dialog>}
    </div>
  );
}

/** Trims a pasted path and drops the quotes that Explorer's "Copy as path" adds. */
export function cleanPath(raw: string): string {
  return raw.trim().replace(/^"(.*)"$/, '$1').trim();
}
