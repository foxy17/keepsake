import type { ExtrasStatus, GlobalSettings } from '@photofinder/shared';
import { useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';

export interface ExtraModelsProps {
  settings: GlobalSettings;
  disabled?: boolean;
  onChange: (settings: GlobalSettings) => void;
}

/** Download size of the three extra model files, used until the server has answered. */
const FALLBACK_BYTES = 28_353_400;
/** How often the status is fetched while the models download or load. */
const POLL_MS = 2000;

const mb = (bytes: number) => Math.round(bytes / 1_000_000);

/** The line under the switch: what the extra models are doing now, or null when there is nothing to say. */
export function extrasLine(enabled: boolean, x: ExtrasStatus | undefined): string | null {
  if (!enabled || !x) return null;
  switch (x.state) {
    case 'gallery_only':
      return null;
    case 'downloading': {
      const done = x.files.reduce((sum, f) => sum + f.done, 0);
      return `Downloading… ${mb(done)} of ${mb(x.total_bytes)} MB`;
    }
    case 'loading':
      return 'Getting the extra models ready…';
    case 'ready':
      return "On. Photos indexed earlier need Analyse photos on the event's Indexing tab.";
    case 'missing':
      // On, but nothing is loading them (they were never started, or stopped without a reason).
      return 'Extra photo analysis is on, but its models are not loaded.';
    case 'error':
      return x.error ? `The extra models could not be set up. ${x.error}` : 'The extra models could not be set up.';
  }
}

/** Settings: switch the extra models (eyes, quality, smile) on or off, with download progress. */
export function ExtraModels({ settings, onChange, disabled }: ExtraModelsProps) {
  const api = useApi();
  const models = usePoll(
    () => api.models(),
    (m) => (m?.extras?.state === 'downloading' || m?.extras?.state === 'loading' ? POLL_MS : null),
    [api],
  );
  // The value being saved, shown on the switch until the server answers.
  const [pending, setPending] = useState<boolean | null>(null);
  const busy = disabled || pending !== null;
  const [saveError, setSaveError] = useState<string | null>(null);
  const extras = models.data?.extras ?? undefined;
  const enabled = settings.extra_models;
  const line = extrasLine(enabled, extras);

  async function save(extra_models: boolean) {
    setPending(extra_models);
    setSaveError(null);
    try {
      const next = await api.patchSettings({ extra_models });
      // The server has started (or stopped) the models by now: show where they are before the
      // switch flips, so an old status never shows next to the new setting.
      try {
        models.set(await api.models());
      } catch {
        models.reload();
      }
      onChange(next);
    } catch (e) {
      setSaveError(`Not saved. ${errorText(e)}`);
      models.reload();
    } finally {
      setPending(null);
    }
  }

  return (
    <div class="field">
      <label class="check">
        <input
          type="checkbox"
          data-testid="extra-models-toggle"
          checked={pending ?? enabled}
          disabled={busy}
          onChange={(e) => void save(e.currentTarget.checked)}
        />
        <span>
          Extra photo analysis
          <small class="hint">
            Finds closed eyes, soft faces and smiles so similar shots can be tidied. Downloads {mb(extras?.total_bytes ?? FALLBACK_BYTES)} MB once.
          </small>
        </span>
      </label>
      {line && (
        <small class={extras?.state === 'error' ? 'error' : 'hint'} data-testid="extra-models-status" role="status">
          {line}
        </small>
      )}
      {enabled && (extras?.state === 'error' || extras?.state === 'missing') && (
        <button type="button" class="btn small" data-testid="extra-models-retry" disabled={busy} onClick={() => void save(true)}>
          Try again
        </button>
      )}
      {saveError && <small class="error">{saveError}</small>}
    </div>
  );
}
