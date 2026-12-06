import { APP_NAME, type DetectorModel, type GlobalSettingsPatch } from '@photofinder/shared';
import { useContext, useState } from 'preact/hooks';
import { ModelsContext, errorText, useApi, usePoll } from '../api';

const NEEDS_RESTART: (keyof GlobalSettingsPatch)[] = ['port', 'detector_model', 'index_threads', 'use_directml'];

/** `#/settings`: app-wide settings and the admin password. */
export function Settings({ version }: { version: string }) {
  const api = useApi();
  const settings = usePoll(() => api.settings(), () => null, [api]);
  const models = useContext(ModelsContext);
  const [restart, setRestart] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  async function patch(p: GlobalSettingsPatch) {
    setError(null);
    setSaved(false);
    try {
      settings.set(await api.patchSettings(p));
      setSaved(true);
      if (NEEDS_RESTART.some((k) => k in p)) setRestart(true);
    } catch (e) {
      setError(errorText(e));
    }
  }

  const s = settings.data;
  if (!s) return <div class="card">{settings.error ? <p class="error">{errorText(settings.error)}</p> : <p class="muted">Loading…</p>}</div>;

  return (
    <div class="settings">
      <div class="page-head">
        <h1>Settings</h1>
        <p class="muted">These apply to all events.</p>
      </div>
      {restart && (
        <p class="notice" role="status" data-testid="settings-restart-note">
          Restart {APP_NAME} to apply.
        </p>
      )}
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
      {saved && !error && !restart && (
        <p class="success small" role="status">
          Saved.
        </p>
      )}

      <section class="card">
        <h2>This computer</h2>
        <div class="two-col">
          <NumberField
            label="Port"
            testid="settings-port"
            value={s.port}
            min={1024}
            max={65534}
            hint={`The dashboard runs at http://localhost:${s.port}/admin/. Guests use the next port up (${s.port + 1}) through the public link.`}
            onCommit={(port) => patch({ port })}
          />
          <NumberField
            label="Photos indexed at once (CPU threads)"
            testid="settings-threads"
            value={s.index_threads}
            min={1}
            max={64}
            hint="More is faster but leaves less for everything else on this computer."
            onCommit={(index_threads) => patch({ index_threads })}
          />
        </div>
        <div class="field">
          <label>
            <span>Data folder</span>
            <input class="mono" data-testid="settings-data-dir" value={s.data_dir} readOnly />
          </label>
          <small class="hint">Where {APP_NAME} keeps its index, thumbnails and logs. Your original photos are never stored here.</small>
        </div>
      </section>

      <section class="card">
        <h2>Face recognition</h2>
        <div class="field">
          <label>
            <span>Face finder</span>
            <select
              data-testid="settings-detector"
              value={s.detector_model}
              onChange={(e) => patch({ detector_model: e.currentTarget.value as DetectorModel })}
            >
              <option value="scrfd_10g">Most accurate (finds small and distant faces)</option>
              <option value="scrfd_2_5g">Faster (good for close-up photos)</option>
            </select>
          </label>
          <small class="hint">After switching, rescan your events so every photo uses the same finder.</small>
        </div>
        <Toggle
          testid="settings-directml"
          checked={s.use_directml}
          label="Use the graphics card (DirectML)"
          hint={
            models?.provider
              ? `Faster indexing on most Windows PCs. Currently running on: ${models.provider}.`
              : 'Faster indexing on most Windows PCs. Falls back to the CPU if the graphics card is not supported.'
          }
          onChange={(use_directml) => patch({ use_directml })}
        />
      </section>

      <section class="card">
        <h2>Security</h2>
        <Toggle
          testid="settings-expose-admin"
          checked={s.expose_admin}
          label="Allow opening this dashboard through the public link"
          hint="Off is safest: the dashboard then only opens on this computer. When on, it still asks for the admin password."
          onChange={(expose_admin) => patch({ expose_admin })}
        />
        <hr />
        <AdminPassword />
      </section>

      <p class="faint small">
        {APP_NAME} {version}
      </p>
    </div>
  );
}

function NumberField(props: {
  label: string;
  testid: string;
  value: number;
  min: number;
  max: number;
  hint: string;
  onCommit: (v: number) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  return (
    <div class="field">
      <label>
        <span>{props.label}</span>
        <input
          type="number"
          data-testid={props.testid}
          min={props.min}
          max={props.max}
          value={props.value}
          onChange={(e) => {
            const v = Number(e.currentTarget.value);
            if (!Number.isInteger(v) || v < props.min || v > props.max) {
              setError(`Use a whole number from ${props.min} to ${props.max}.`);
              return;
            }
            setError(null);
            if (v !== props.value) props.onCommit(v);
          }}
        />
      </label>
      {error ? <small class="error">{error}</small> : <small class="hint">{props.hint}</small>}
    </div>
  );
}

function Toggle(props: { testid: string; checked: boolean; label: string; hint: string; onChange: (v: boolean) => void }) {
  return (
    <label class="check">
      <input type="checkbox" data-testid={props.testid} checked={props.checked} onChange={(e) => props.onChange(e.currentTarget.checked)} />
      <span>
        {props.label}
        <small class="hint">{props.hint}</small>
      </span>
    </label>
  );
}

function AdminPassword() {
  const api = useApi();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [confirm, setConfirm] = useState('');
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: Event) {
    e.preventDefault();
    setMsg(null);
    if (!current) return setMsg({ ok: false, text: 'Type your current admin password.' });
    if (next.length < 8) return setMsg({ ok: false, text: 'Use at least 8 characters for the new password.' });
    if (next !== confirm) return setMsg({ ok: false, text: "The new passwords don't match." });
    setBusy(true);
    try {
      await api.changePassword({ current, new: next });
      setCurrent('');
      setNext('');
      setConfirm('');
      setMsg({ ok: true, text: 'Admin password changed.' });
    } catch (err) {
      setMsg({ ok: false, text: errorText(err) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} noValidate>
      <strong>Change admin password</strong>
      <div class="three-col">
        <label class="field">
          <span>Current password</span>
          <input type="password" data-testid="admin-pw-current" autoComplete="current-password" value={current} onInput={(e) => setCurrent(e.currentTarget.value)} />
        </label>
        <label class="field">
          <span>New password</span>
          <input type="password" data-testid="admin-pw-new" autoComplete="new-password" value={next} onInput={(e) => setNext(e.currentTarget.value)} />
        </label>
        <label class="field">
          <span>New password again</span>
          <input type="password" data-testid="admin-pw-confirm" autoComplete="new-password" value={confirm} onInput={(e) => setConfirm(e.currentTarget.value)} />
        </label>
      </div>
      {msg && (
        <p class={msg.ok ? 'success' : 'error'} role="status">
          {msg.text}
        </p>
      )}
      <button class="btn" type="submit" data-testid="admin-pw-submit" disabled={busy}>
        Change admin password
      </button>
    </form>
  );
}
