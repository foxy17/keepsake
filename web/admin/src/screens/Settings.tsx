import { APP_NAME, type DetectorModel, type GlobalSettingsPatch } from '@photofinder/shared';
import type { ComponentChildren } from 'preact';
import { useContext, useState } from 'preact/hooks';
import { ModelsContext, errorText, useApi, usePoll } from '../api';
import { SaveNote, useSaveFeedback } from '../components/EventSettings';
import { SettingsNav } from '../components/SettingsNav';
import { Appearance } from '../components/Appearance';
import { ExtraModels } from '../components/ExtraModels';
import { DASHBOARD_THEME_KEY, dashboardTheme } from '../lib/theme';
import '../components/EventSettings.css';

export function movedDashboard(href: string, previous: number, saved: number, theme: string): URL | null {
  const next = new URL(href);
  // Keepsake serves plain HTTP. A proxy's public address can stay on its own port.
  if (next.protocol !== 'http:' || Number(next.port) !== previous || previous === saved) return null;
  next.port = String(saved);
  next.searchParams.set('dashboardTheme', theme);
  return next;
}

/** `#/settings`: app-wide settings and the admin password. */
export function Settings({ version, refreshModels }: { version: string; refreshModels: () => void }) {
  const api = useApi();
  const [theme, setTheme] = useState(dashboardTheme);
  const settings = usePoll(() => api.settings(), () => null, [api]);
  const models = useContext(ModelsContext);
  const { fb, show } = useSaveFeedback();
  const [pending, setPending] = useState<string | null>(null);

  /** Saves one setting and reports it beside its control; on failure `restore` puts the control back. */
  async function patch(p: GlobalSettingsPatch, key: string, ok: string, restore?: () => void) {
    // Show the new value while it saves, so a re-render meanwhile can't flip the control back.
    const before = settings.data;
    setPending(key);
    if (before) settings.set({ ...before, ...p });
    show(null);
    try {
      const saved = await api.patchSettings(p);
      settings.set(saved);
      if (p.port !== undefined && before) {
        const next = movedDashboard(window.location.href, before.port, saved.port, theme);
        if (next) {
          window.location.replace(next);
          return;
        }
      }
      if (p.detector_model !== undefined || p.use_directml !== undefined || p.index_threads !== undefined) refreshModels();
      show({ key, ok: true, text: ok });
    } catch (e) {
      if (before) settings.set(before);
      show({ key, ok: false, text: `Not saved. ${errorText(e)}` });
      restore?.();
    } finally {
      setPending(null);
    }
  }

  const s = settings.data;
  if (!s) return <div class="card">{settings.error ? <p class="error">{errorText(settings.error)}</p> : <p class="muted">Loading…</p>}</div>;
  const busy = pending !== null;
  const processing = models?.state !== 'gallery_only';

  return (
    <div class="settings">
      <div class="page-head">
        <h1>App settings</h1>
        <p class="muted">These apply to all events. Each event has its own Event settings tab.</p>
      </div>

      <div class="settings-layout">
        <SettingsNav sections={[
          ['app-theme', 'Appearance'],
          ['computer', 'This computer'],
          ...(processing ? [['recognition', 'Face recognition'] as const] : []),
          ['security', 'Security'],
        ]} />
        <div class="settings-content">
          <div id="app-theme" tabIndex={-1}>
            <Appearance scope="dashboard" value={theme} onChange={(next) => {
              document.documentElement.dataset.theme = next;
              setTheme(next);
              try {
                localStorage.setItem(DASHBOARD_THEME_KEY, next);
                show({ key: 'theme', ok: true, text: 'Dashboard theme saved.' });
              } catch {
                show({ key: 'theme', ok: false, text: 'Theme applied for this visit. Browser storage is unavailable.' });
              }
            }}>
              <SaveNote fb={fb} k="theme" />
            </Appearance>
          </div>

          <section class="card" id="computer" tabIndex={-1}>
            <h2>This computer</h2>
            {s.start_with_windows !== undefined && (
              <Toggle
                testid="settings-startup"
                label="Start Keepsake when I sign in to Windows"
                hint="Runs in the system tray without opening a browser. Use the tray icon to open the dashboard or quit."
                checked={s.start_with_windows}
                disabled={busy}
                note={<SaveNote fb={fb} k="startup" />}
                onChange={(start_with_windows, restore) =>
                  patch({ start_with_windows }, 'startup', start_with_windows ? 'Keepsake will start at sign-in.' : 'Automatic startup is off.', restore)}
              />
            )}
            {busy && <p role="status">{pending === 'startup' ? 'Saving…' : pending === 'port' ? 'Checking both ports…' : pending === 'expose' ? 'Saving…' : 'Preparing face recognition. This may download model files. Current jobs can continue.'}</p>}
            <div class="two-col">
              <NumberField
                label="Port"
                testid="settings-port"
                value={s.port}
                min={1024}
                max={65534}
                disabled={busy || s.port_locked}
                hint={s.port_locked
                  ? 'Ports are set by the launch command or deployment. Change them there.'
                  : `Guests use port ${s.port + 1}. Changing ports moves both addresses immediately. Stop any temporary public link first.`}
                note={<SaveNote fb={fb} k="port" />}
                onCommit={(port, restore) => patch({ port }, 'port', `Dashboard moved to port ${port}. Guests use ${port + 1}.`, restore)}
              />
              {processing && <NumberField
                label="Photos indexed at once (CPU threads)"
                testid="settings-threads"
                disabled={busy}
                value={s.index_threads}
                min={1}
                max={64}
                hint="New jobs use this setting. More threads use more CPU and memory."
                note={<SaveNote fb={fb} k="threads" />}
                onCommit={(index_threads, restore) => patch({ index_threads }, 'threads', 'Indexing speed updated.', restore)}
              />}
            </div>
            <div class="field">
              <label>
                <span>Data folder</span>
                <input class="mono" data-testid="settings-data-dir" value={s.data_dir} readOnly />
              </label>
              <small class="hint">Where {APP_NAME} keeps its index, previews, guest uploads, Google Drive imports and logs.</small>
            </div>
          </section>

          {processing && <section class="card" id="recognition" tabIndex={-1}>
            <h2>Face recognition</h2>
            <div class="field">
              {models?.state === 'error' && (
                <button class="btn" disabled={busy} onClick={() => patch({ detector_model: s.detector_model }, 'detector', 'Face recognition ready.')}>
                  Retry face recognition
                </button>
              )}
              <label>
                <span>Face finder</span>
                <select
                  data-testid="settings-detector"
                  disabled={busy}
                  value={s.detector_model}
                  onChange={(e) => {
                    const el = e.currentTarget;
                    const was = s.detector_model;
                    void patch({ detector_model: el.value as DetectorModel }, 'detector', 'Face finder updated.', () => (el.value = was));
                  }}
                >
                  <option value="scrfd_10g">Most accurate (finds small and distant faces)</option>
                  <option value="scrfd_2_5g">Faster (good for close-up photos)</option>
                </select>
              </label>
              <small class="hint">New jobs use this face finder. Running jobs and existing matches stay unchanged.</small>
              <SaveNote fb={fb} k="detector" />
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
              disabled={busy}
              note={<SaveNote fb={fb} k="directml" />}
              onChange={(use_directml, restore) => patch({ use_directml }, 'directml', 'Graphics setting applied.', restore)}
            />
            <ExtraModels settings={s} disabled={busy} onChange={settings.reload} />
          </section>}

          <section class="card" id="security" tabIndex={-1}>
            <h2>Security</h2>
            <Toggle
              testid="settings-expose-admin"
              disabled={busy}
              checked={s.expose_admin}
              label="Allow opening this dashboard through the public link"
              hint="Off is safest: the dashboard then only opens on this computer. When on, it still asks for the admin password. Applies as soon as it is saved."
              note={<SaveNote fb={fb} k="expose" />}
              onChange={(expose_admin, restore) =>
                patch(
                  { expose_admin },
                  'expose',
                  expose_admin ? 'Saved. The dashboard opens through the public link now.' : 'Saved. The dashboard only opens on this computer now.',
                  restore,
                )
              }
            />
            <hr />
            <AdminPassword />
          </section>
        </div>
      </div>
      <p class="faint small">
        {APP_NAME} {version}
      </p>
    </div>
  );
}

/** A number input that saves on change. */
function NumberField(props: {
  label: string;
  testid: string;
  value: number;
  disabled?: boolean;
  min: number;
  max: number;
  hint: string;
  note: ComponentChildren;
  onCommit: (v: number, restore: () => void) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  // What the person typed while it isn't saved, so an invalid value stays on screen next to its error.
  const [draft, setDraft] = useState<string | null>(null);
  const valid = (raw: string) => {
    const v = Number(raw);
    return raw.trim() !== '' && Number.isInteger(v) && v >= props.min && v <= props.max;
  };
  return (
    <div class="field">
      <label>
        <span>{props.label}</span>
        <input
          type="number"
          data-testid={props.testid}
          disabled={props.disabled}
          min={props.min}
          max={props.max}
          value={draft ?? props.value}
          aria-invalid={error ? true : undefined}
          onInput={(e) => {
            const raw = e.currentTarget.value;
            setDraft(raw);
            // Clear the error as soon as the value is fixed, without waiting for the field to lose focus.
            if (error && valid(raw)) setError(null);
          }}
          onChange={(e) => {
            const el = e.currentTarget;
            if (!valid(el.value)) {
              setError(`Use a whole number from ${props.min} to ${props.max}.`);
              return;
            }
            const v = Number(el.value);
            setError(null);
            setDraft(null);
            const was = props.value;
            if (v !== was) props.onCommit(v, () => (el.value = String(was)));
          }}
        />
      </label>
      {error ? <small class="error">{error}</small> : <small class="hint">{props.hint}</small>}
      {props.note}
    </div>
  );
}

function Toggle(props: {
  testid: string;
  checked: boolean;
  label: string;
  hint: string;
  disabled?: boolean;
  note: ComponentChildren;
  onChange: (v: boolean, restore: () => void) => void;
}) {
  return (
    <div class="field">
      <label class="check">
        <input
          type="checkbox"
          data-testid={props.testid}
          disabled={props.disabled}
          checked={props.checked}
          onChange={(e) => {
            const el = e.currentTarget;
            const was = props.checked;
            props.onChange(el.checked, () => (el.checked = was));
          }}
        />
        <span>
          {props.label}
          <small class="hint">{props.hint}</small>
        </span>
      </label>
      {props.note}
    </div>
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
