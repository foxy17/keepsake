import { Dialog } from '@photofinder/shared/navigation';
import { useContext, useState } from 'preact/hooks';
import { type DriveImport, errorText, ModelsContext, useApi, usePoll } from '../api';
import { plural } from '../lib/format';
import { DriveLogin, redirectUri } from './DriveLogin';
import { BrowseFolder, cleanPath } from './FolderInput';
import './DrivePicker.css';

type Props = { value: string; onPick: (path: string) => void };
type Method = 'oauth' | 'service' | 'desktop' | 'rclone';

export function DrivePicker({ value, onPick }: Props) {
  const models = useContext(ModelsContext);
  const [open, setOpen] = useState(false);
  if (models?.state === 'gallery_only') return null;
  const path = cleanPath(value);
  const managed = /[\\/]\.sources[\\/]google[\\/][^\\/]+[\\/]photos[\\/]?$/i.test(path);
  return <>
    <button type="button" class="btn drive-open" onClick={() => setOpen(true)}>
      {managed ? 'Manage Google Drive…' : 'Google Drive…'}
    </button>
    {open && <Dialog title="Google Drive" onClose={() => setOpen(false)}>
      <DriveFolder value={path} close={() => setOpen(false)} onPick={dir => { onPick(dir); setOpen(false); }} />
    </Dialog>}
  </>;
}

function DriveFolder({ value, onPick, close }: Props & { close: () => void }) {
  const api = useApi();
  const status = usePoll(() => api.drive(), data => data?.busy ? 1500 : null, [api]);
  const data = status.data;
  const current = data?.imports.find(item => item.photo_dir === value);
  const [choice, setChoice] = useState<Method>();
  const method = choice ?? (current?.service ? 'service' : 'oauth');
  const mounted = method === 'desktop' || method === 'rclone';
  const service = method === 'service';
  const [input, setInput] = useState<string>();
  const [mount, setMount] = useState('');
  const [requested, setRequested] = useState('');
  const [working, setWorking] = useState(false);
  const [error, setError] = useState('');
  const folder = input ?? (current?.service === service ? current.folder : '');
  const busy = working || !!data?.busy;
  const ready = service ? data?.service_configured : data?.connected;
  const finished = !busy && requested && !data?.error && data?.imports.find(item => item.folder === requested && item.service === service);

  async function sync() {
    if (!data || !ready || busy || !folder.trim()) return;
    setError('');
    setWorking(true);
    try {
      const result = await api.driveImport(folder.trim(), service);
      setRequested(result.folder);
      status.set({ ...data, busy: true, error: null });
      status.reload();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setWorking(false);
    }
  }

  async function disconnect() {
    setWorking(true);
    setError('');
    try {
      await api.driveDisconnect();
      status.reload();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setWorking(false);
    }
  }

  return <div class="drive-picker" onKeyDown={e => {
    if (e.key === 'Enter' && e.target instanceof HTMLInputElement) e.preventDefault();
  }}>
    <label class="field">
      <span>Connection</span>
      <select value={method} disabled={working} onChange={e => {
        setChoice(e.currentTarget.value as Method);
        setInput(undefined);
        setMount('');
        setRequested('');
        setError('');
      }}>
        <option value="oauth">Google sign-in</option>
        <option value="service">Service account</option>
        <option value="desktop">Drive for desktop</option>
        <option value="rclone">rclone mount</option>
      </select>
    </label>
    {mounted ? <>
      <p>{method === 'desktop'
        ? 'In Drive for desktop, make the photo folder available offline. Choose it on the computer running Keepsake.'
        : 'Mount Google Drive with rclone on the host. For Docker, use the folder path inside the container.'}</p>
      <label class="field">
        <span>Mounted photo folder</span>
        <input value={mount} spellcheck={false} onInput={e => setMount(e.currentTarget.value)} />
      </label>
      <BrowseFolder value={mount} onPick={setMount} />
    </> : <>
      {status.error ? <p class="error" role="alert">{errorText(status.error)} <button class="btn small" type="button" onClick={status.reload}>Retry</button></p>
        : !data ? <p role="status">Checking connection…</p>
        : <>
          {service ? data.service_configured
            ? <p>Share the folder with <strong>{data.service_email || 'the service account'}</strong> as a Viewer. Allow downloads.</p>
            : <p>Save the service account key as <code>connectors/google-service.json</code> in the Keepsake data folder.</p>
            : data.connected
              ? <details>
                  <summary>Google account connected</summary>
                  {!busy && <DriveLogin reload={status.reload} />}
                  <p>Disconnecting stops future imports with this account across all events. Local photos stay available.</p>
                  <button type="button" class="btn" disabled={busy} onClick={disconnect}>Disconnect Google account</button>
                </details>
              : data.oauth_configured ? <DriveLogin reload={status.reload} /> : <>
                  <p>Register this redirect address for a Google web client.</p>
                  <code>{redirectUri}</code>
                  <p>Save its credentials as <code>connectors/google-client.json</code> in the Keepsake data folder.</p>
                </>}
          {!ready && <button type="button" class="btn" onClick={status.reload}>Check connection</button>}
          {ready && <>
            <label class="field">
              <span>Drive folder link or ID</span>
              <input spellcheck={false} autoComplete="off" value={folder} disabled={busy}
                placeholder="https://drive.google.com/drive/folders/…"
                onInput={e => { setInput(e.currentTarget.value); setRequested(''); setError(''); }} />
            </label>
            <p class="small">Keep enough disk space for a local copy, including subfolders. Refresh downloads new and changed photos. Removing a file from Drive leaves its local copy in place.</p>
          </>}
          {data.busy && <p role="status">Copying photos… You can close this window and return to previous imports.</p>}
          {data.error && <p class="error" role="alert">Last import failed. {data.error}</p>}
          {finished && <p role="status">{plural(finished.count, 'photo')} copied locally. {finished.photo_dir === value && 'Run Rescan folder on the Indexing tab.'}</p>}
          {data.imports.length > 0 && <details>
            <summary>Previous imports ({data.imports.length})</summary>
            {data.imports.map(item => <ImportRow key={item.photo_dir} item={item} onPick={onPick} />)}
          </details>}
        </>}
    </>}
    {error && <p role="alert" class="error">{error}</p>}
    <a href="https://foxy17.github.io/keepsake/guide/google-drive/" target="_blank" rel="noreferrer">Google Drive setup guide</a>
    <div class="dialog-actions">
      <button type="button" class="btn" onClick={close}>Close</button>
      {mounted ? <button type="button" class="btn primary" disabled={!cleanPath(mount)} onClick={() => onPick(cleanPath(mount))}>Use mounted folder</button>
        : finished && finished.photo_dir !== value
          ? <button type="button" class="btn primary" onClick={() => onPick(finished.photo_dir)}>Use imported photos</button>
          : ready && !status.error && <button type="button" class="btn primary" disabled={busy || !folder.trim()} onClick={sync}>
              {current && folder === current.folder && current.service === service ? 'Refresh from Drive' : 'Import photos'}
            </button>}
    </div>
  </div>;
}

function ImportRow({ item, onPick }: { item: DriveImport; onPick: Props['onPick'] }) {
  return <div class="drive-row">
    <div>
      <a href={'https://drive.google.com/drive/folders/' + encodeURIComponent(item.folder)} target="_blank" rel="noreferrer">{item.folder}</a>
      <small class="hint">{plural(item.count, 'photo')} · {new Date(item.updated_at * 1000).toLocaleString()}</small>
    </div>
    <button type="button" class="btn small" onClick={() => onPick(item.photo_dir)}>Use folder</button>
  </div>;
}
