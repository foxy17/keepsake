import { Enlarge } from './Enlarge';
import { GuestPreview } from './GuestPreview';
import type { EventAdmin, TunnelStatus, ShareFolder, ShareFolderChange } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { guestOrigin } from '../lib/invite';
import { copyText } from './LinkList';
import './ShareFolders.css';

export function toggleId(ids: number[], id: number) {
  return ids.includes(id) ? ids.filter((n) => n !== id) : [...ids, id];
}

function count(ids: number[]) {
  return ids.length + (ids.length === 1 ? ' photo' : ' photos');
}

function FolderLink({ folder, origin }: { folder: ShareFolder; origin: string | null }) {
  const url = (origin ?? location.origin).replace(/\/+$/, '') + folder.path;
  const [copied, setCopied] = useState<string | null>(null);
  return (
    <div class="share-folder-actions row">
      <a class="btn small" href={folder.path} target="_blank" rel="noreferrer">Preview</a>
      <button class="btn small primary" onClick={async () => setCopied(await copyText(url) ? url : '')}>
        {copied === url ? 'Copied' : origin ? 'Copy folder link' : 'Copy local link'}
      </button>
      {copied === '' && <input aria-label="Folder link" readOnly value={url} onFocus={(e) => e.currentTarget.select()} />}
    </div>
  );
}

type AddProps = { eventId: number; ids: number[]; disabled?: boolean; onDone(): void };

export function AddToFolder(props: AddProps) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button class="btn small" data-testid="add-to-share-folder" type="button" disabled={!props.ids.length || props.disabled}
        title={props.disabled ? 'Select shared photos only' : 'Share just the selected photos'}
        onClick={() => setOpen(true)}>Add to share folder</button>
      {open && <FolderPicker {...props} close={() => setOpen(false)} />}
    </>
  );
}

function FolderPicker({ eventId, ids, close, onDone }: AddProps & { close(): void }) {
  const api = useApi();
  const folders = usePoll(() => api.shareFolders(eventId), () => null, [api, eventId]);
  const tunnel = usePoll(() => api.tunnel(), () => null, [api]);
  const [target, setTarget] = useState(0);
  const [name, setName] = useState('');
  const [result, setResult] = useState<ShareFolder | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const existing = folders.data?.find((folder) => folder.id === target);
  const extra = existing ? ids.filter((id) => !existing.ids.includes(id)) : ids;
  function finish() {
    if (busy) return;
    close();
    if (result) onDone();
  }

  async function save() {
    setBusy(true);
    setError('');
    try {
      const rows = await api.editShareFolder(eventId, target
        ? { action: 'add', id: target, ids: extra }
        : { action: 'create', name: name.trim(), ids });
      const updated = target ? rows.find((row) => row.id === target) : rows[0];
      if (updated) setResult(updated);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog title={result ? 'Folder ready' : 'Add to share folder'} onClose={finish}>
      {result ? (
        <>
          <h3 class="folder-name">{result.name}</h3>
          <p>{count(result.ids)} in this folder. Manage it in Sharing.</p>
          {!guestOrigin(tunnel.data) && <p class="muted small">For guests outside this computer, set up a public link in Sharing.</p>}
          <FolderLink folder={result} origin={guestOrigin(tunnel.data)} />
          <div class="dialog-actions"><button class="btn" onClick={finish}>Done</button></div>
        </>
      ) : (
        <>
          <div class="folder-strip">
            {ids.slice(0, 5).map((id) => <Enlarge key={id} eventId={eventId} id={id} name={'photo ' + id} page={() => ids}>
              <img alt="" src={api.eventPhotoThumbUrl(eventId, id)} />
            </Enlarge>)}
            <strong>{count(ids)}</strong>
          </div>
          {folders.error ? <button class="btn" onClick={folders.reload}>Retry loading folders</button>
            : !folders.data ? <p>Loading folders…</p> : (
              <fieldset class="folder-fields" disabled={busy}>
                {folders.data.length > 0 && (
                  <label class="field">Share folder
                    <select value={target} onChange={(e) => setTarget(Number(e.currentTarget.value))}>
                      <option value={0}>New folder</option>
                      {folders.data.map((folder) => <option key={folder.id} value={folder.id}>{folder.name} ({folder.ids.length})</option>)}
                    </select>
                  </label>
                )}
                {!target && <label class="field">Folder name
                  <input maxLength={80} placeholder="Family portraits" value={name} onInput={(e) => setName(e.currentTarget.value)} />
                </label>}
                <p class="muted small">Anyone with this link can open the folder without the event password. They can also see published event highlights and find their matches across the event when face search is available.</p>
                {target > 0 && !extra.length && <p role="status">These photos are already in this folder.</p>}
                {error && <p role="alert" class="error">{error}</p>}
                <div class="dialog-actions">
                  <button class="btn ghost" onClick={finish}>Cancel</button>
                  <button class="btn primary" disabled={!extra.length || (!target && !name.trim())} onClick={save}>
                    {target ? 'Add ' + count(extra) : 'Create folder'}
                  </button>
                </div>
              </fieldset>
            )}
        </>
      )}
    </Dialog>
  );
}

export function ShareFolders({ event, tunnel }: { event: EventAdmin; tunnel: TunnelStatus }) {
  const eventId = event.id;
  const origin = guestOrigin(tunnel);
  const api = useApi();
  const folders = usePoll(() => api.shareFolders(eventId), () => null, [api, eventId]);
  const [editing, setEditing] = useState<number | null>(null);
  return (
    <section class="card share-folders" aria-labelledby="share-folders-title">
      <h2 id="share-folders-title">Share folders</h2>
      <p class="muted small">In <b>Photos</b> or <b>People</b>, select pictures and choose <b>Add to share folder</b>.</p>
      {!origin && !!folders.data?.length && <p class="muted small">Set up a public link above to share outside this computer.</p>}
      {folders.error && <button class="btn" onClick={folders.reload}>Retry loading folders</button>}
      {!!folders.data?.length && <p class="small">Folder links skip the event password and include published event highlights. Selfie search covers the entire event.</p>}
      {folders.data?.map((folder) => (
        <div key={folder.id} class="folder-row">
          <div class="row share-folder-actions">
            <div class="folder-summary">
              {folder.ids.length > 0 && <Enlarge eventId={eventId} id={folder.ids[0]} name={folder.name} page={() => folder.ids}>
                <img alt="" loading="lazy" src={api.eventPhotoThumbUrl(eventId, folder.ids[0])} />
              </Enlarge>}
              <div><h3>{folder.name}</h3><small>{count(folder.ids)}</small></div>
            </div>
            <FolderLink origin={origin} folder={folder} />
            <button class="btn small" aria-expanded={editing === folder.id}
              onClick={() => setEditing(editing === folder.id ? null : folder.id)}>
              {editing === folder.id ? 'Close' : 'Manage'}
            </button>
          </div>
          <GuestPreview kind="folder" event={event} tunnel={tunnel} href={origin ? origin.replace(/\/+$/, '') + folder.path : folder.path} />
          {editing === folder.id && <FolderEditor folder={folder} eventId={eventId} update={folders.set} />}
        </div>
      ))}
    </section>
  );
}

function FolderEditor({ folder, eventId, update }: { folder: ShareFolder; eventId: number; update(rows: ShareFolder[]): void }) {
  const api = useApi();
  const [name, setName] = useState(folder.name);
  const [selected, setSelected] = useState<number[]>([]);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const id = folder.id;
  async function change(body: ShareFolderChange) {
    setBusy(true);
    setError('');
    try {
      update(await api.editShareFolder(eventId, body));
      if (body.action === 'remove') setSelected([]);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
      setConfirm(false);
    }
  }
  return (
    <fieldset class="folder-fields" disabled={busy}>
      <div class="row share-folder-actions">
        <label class="field">Folder name
          <input maxLength={80} value={name} onInput={(e) => setName(e.currentTarget.value)} />
        </label>
        <button class="btn small" disabled={!name.trim() || name.trim() === folder.name}
          onClick={() => change({ action: 'rename', id, name: name.trim() })}>Rename</button>
      </div>
      <p class="muted small">Removing photos here keeps the originals. Guests can’t see photos marked Not shared.</p>
      <div class="thumb-grid folder-members">
        {folder.ids.map((photo) => (
          <div class="view-anchor" key={photo}>
            <button class="thumb folder-pick" aria-label={'Photo ' + photo} aria-pressed={selected.includes(photo)}
              onClick={() => setSelected(toggleId(selected, photo))}>
              <img alt="" loading="lazy" src={api.eventPhotoThumbUrl(eventId, photo)} />
            </button>
            <Enlarge eventId={eventId} id={photo} name={'photo ' + photo} page={() => folder.ids} />
          </div>
        ))}
      </div>
      {error && <p class="error" role="alert">{error}</p>}
      <div class="row share-folder-actions">
        <button class="btn" disabled={!selected.length} onClick={() => change({ action: 'remove', id, ids: selected })}>
          {selected.length ? 'Remove ' + count(selected) : 'Remove selected'}
        </button>
        <button class="btn danger" onClick={() => setConfirm(true)}>Revoke link</button>
      </div>
      {confirm && <Dialog title="Revoke this folder link?" onClose={() => setConfirm(false)}>
        <p>This deletes the share folder “{folder.name}” and stops access through its link. The original photos stay in the event.</p>
        <div class="dialog-actions">
          <button class="btn ghost" onClick={() => setConfirm(false)}>Cancel</button>
          <button class="btn danger" disabled={busy} onClick={() => change({ action: 'revoke', id })}>Revoke and delete folder</button>
        </div>
      </Dialog>}
    </fieldset>
  );
}
