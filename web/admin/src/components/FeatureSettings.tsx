import type { CleanupMode, EventAdmin, EventFeatures, EventFeaturesPatch, Strictness } from '@photofinder/shared';
import { useContext, useEffect, useRef, useState } from 'preact/hooks';
import { ModelsContext } from '../api';
import { fromLocalInput, toLocalInput } from '../lib/format';
import { type Patch, type SaveFeedback, SaveNote } from './EventSettings';
import './FeatureSettings.css';

/** Which groups are shown. Both are live since Phase 2. */
export const FEATURES_LIVE = { people: true, cleanupMode: true };

/** Ends of the "Background faces" slider; the server refuses anything outside them. */
const BG_RATIO_MIN = 0.1;
const BG_RATIO_MAX = 0.6;

const STRICTNESS: [Strictness, string][] = [
  ['strict', 'Strict'],
  ['normal', 'Normal'],
  ['loose', 'Loose'],
];
const CLEANUP: [CleanupMode, string][] = [
  ['off', 'Off'],
  ['collapse', 'Collapse similar shots'],
  ['collapse_hide', 'Collapse and hide bad shots'],
];

export interface FeatureSettingsProps {
  group: 'guest' | 'processing';
  event: EventAdmin;
  patch: Patch;
  fb: SaveFeedback | null;
}

type Save = (p: EventFeaturesPatch, key: string, ok: string) => Promise<boolean>;

/** The event's settings for link expiry, photo analysis, people and guest uploads. */
export function FeatureSettings({ event, patch, fb, group }: FeatureSettingsProps) {
  const galleryOnly = useContext(ModelsContext)?.state === 'gallery_only';
  // Values being saved, shown until the reply so a re-render meanwhile can't flip a control back.
  const [pending, setPending] = useState<EventFeaturesPatch>({});
  const f = { ...event.features, ...pending } as EventFeatures;

  const save: Save = async (p, key, ok) => {
    setPending((prev) => ({ ...prev, ...p }));
    const done = await patch({ features: p }, key, ok);
    setPending((prev) => {
      const next = { ...prev };
      for (const k of Object.keys(p)) delete next[k as keyof EventFeaturesPatch];
      return next;
    });
    return done;
  };

  if (group === 'guest') return (
    <>
      <section class="card" aria-labelledby="access-heading">
        <h2 id="access-heading">Link and download deadlines</h2>
        <p class="muted small">Times are in this computer's time zone. A time in the past closes it at once.</p>
        <TimeField
          id="expires-at"
          label="Link works until"
          value={f.expires_at}
          fb={fb}
          onSave={(t) => save({ expires_at: t }, 'expires-at', t === null ? 'The link no longer closes.' : 'Link end saved.')}
        />
        <TimeField
          id="downloads-until"
          label="Downloads close at"
          hint="Leave empty to close downloads when the link closes."
          value={f.downloads_until}
          fb={fb}
          onSave={(t) =>
            save({ downloads_until: t }, 'downloads-until', t === null ? 'Downloads now close with the link.' : 'Download end saved.')
          }
        />
      </section>

      <section class="card" aria-labelledby="uploads-heading">
        <h2 id="uploads-heading">Guest uploads</h2>
        <Switch
          id="uploads-enabled"
          label="Guests can add photos"
          checked={f.uploads_enabled}
          fb={fb}
          onSave={(v) => save({ uploads_enabled: v }, 'uploads-enabled', v ? 'Guests can now add photos.' : 'Guest uploads are off.')}
        />
        {f.uploads_enabled && (
          <>
            <div class="two-col">
              <NumberField
                id="upload-max-count"
                label="Uploads per guest"
                value={f.upload_max_count}
                fb={fb}
                onSave={(n) => save({ upload_max_count: n }, 'upload-max-count', 'Upload limit saved.')}
              />
              <NumberField
                id="upload-max-mb"
                label="Max upload size (MB)"
                value={f.upload_max_mb}
                fb={fb}
                onSave={(n) => save({ upload_max_mb: n }, 'upload-max-mb', 'Upload size limit saved.')}
              />
            </div>
            <TimeField
              id="uploads-until"
              label="Uploads open until"
              hint="Leave empty to keep them open as long as the link works."
              value={f.uploads_until}
              fb={fb}
              onSave={(t) =>
                save({ uploads_until: t }, 'uploads-until', t === null ? 'Uploads now stay open with the link.' : 'Upload end saved.')
              }
            />
          </>
        )}
      </section>
    </>
  );

  return (
    <>
      <section class="card" aria-labelledby="analysis-heading">
        <h2 id="analysis-heading">Photo analysis</h2>
        {!galleryOnly && <RatioSlider value={f.bg_face_ratio} fb={fb} save={save} />}
        <div class="field">
          <label>
            <span>Cleanup strictness</span>
            <select
              data-testid="setting-cleanup-strictness"
              disabled={galleryOnly}
              value={f.cleanup_strictness}
              onChange={(e) => {
                const v = e.currentTarget.value as Strictness;
                void save({ cleanup_strictness: v }, 'cleanup-strictness', 'Cleanup strictness saved.');
              }}
            >
              {STRICTNESS.map(([v, label]) => (
                <option key={v} value={v}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <SaveNote fb={fb} k="cleanup-strictness" />
        </div>
        {FEATURES_LIVE.cleanupMode && (
          <div class="field">
            <label>
              <span>Cleanup</span>
              <select
                data-testid="setting-cleanup"
                value={f.cleanup}
                onChange={(e) => {
                  const v = e.currentTarget.value as CleanupMode;
                  void save({ cleanup: v }, 'cleanup', 'Cleanup saved.');
                }}
              >
                {CLEANUP.map(([v, label]) => (
                  <option key={v} value={v}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
            <SaveNote fb={fb} k="cleanup" />
          </div>
        )}
      </section>

      {FEATURES_LIVE.people && (
        <section class="card" aria-labelledby="people-heading">
          <h2 id="people-heading">People</h2>
          <Switch
            id="people-enabled"
            label="People grouping"
            checked={f.people_enabled}
            fb={fb}
            onSave={(v) => save({ people_enabled: v }, 'people-enabled', v ? 'People grouping is on.' : 'People grouping is off.')}
          />
          <div class="field">
            <label>
              <span>Grouping strictness</span>
              <select
                data-testid="setting-people-strictness"
                disabled={galleryOnly}
                value={f.people_strictness}
                onChange={(e) => {
                  const v = e.currentTarget.value as Strictness;
                  void save({ people_strictness: v }, 'people-strictness', 'Grouping strictness saved.');
                }}
              >
                {STRICTNESS.map(([v, label]) => (
                  <option key={v} value={v}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
            <SaveNote fb={fb} k="people-strictness" />
          </div>
          {!galleryOnly && <Switch
            id="guest-family"
            label="Guests can add a family member"
            checked={f.guest_family}
            fb={fb}
            onSave={(v) => save({ guest_family: v }, 'guest-family', 'Family setting saved.')}
          />}
          <Switch
            id="person-links"
            label="Person links allowed"
            checked={f.person_links}
            fb={fb}
            onSave={(v) => save({ person_links: v }, 'person-links', 'Person link setting saved.')}
          />
        </section>
      )}
    </>
  );
}

/** A date and time with a "Clear" button. Saves on change; goes back to the stored time if refused. */
function TimeField(props: {
  id: string;
  label: string;
  hint?: string;
  value: number | null;
  fb: SaveFeedback | null;
  onSave: (t: number | null) => Promise<boolean>;
}) {
  const { id, label, hint, value, fb, onSave } = props;
  const [text, setText] = useState(toLocalInput(value));
  useEffect(() => setText(toLocalInput(value)), [value]);
  // The time being saved, so Enter and the blur after it send it once.
  const sending = useRef<number | null | undefined>(undefined);

  async function commit(t: number | null) {
    sending.current = t;
    try {
      if (!(await onSave(t))) setText(toLocalInput(value));
    } finally {
      sending.current = undefined;
    }
  }

  /**
   * Saves what was typed, on blur or Enter only: browsers fire `change` for every keystroke that
   * leaves a whole date, so a half-typed one (a month typed before the year) would otherwise be
   * saved, and a time in the past closes the album at once. A value the field cannot read (also
   * what the browser gives for a half-typed date) never clears a stored time; "Clear" does that.
   */
  function save(raw: string) {
    const t = fromLocalInput(raw);
    if (t === null) {
      setText(toLocalInput(value));
      return;
    }
    if (t !== value && t !== sending.current) void commit(t);
  }

  return (
    <div class="field">
      <label for={`setting-${id}`}>
        <span>{label}</span>
      </label>
      <div class="row time-row">
        <input
          id={`setting-${id}`}
          type="datetime-local"
          data-testid={`setting-${id}`}
          value={text}
          onInput={(e) => setText(e.currentTarget.value)}
          onChange={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              save(e.currentTarget.value);
            }
          }}
          onBlur={(e) => save(e.currentTarget.value)}
        />
        <button type="button" class="btn ghost" data-testid={`setting-${id}-clear`} disabled={value === null} onClick={() => void commit(null)}>
          Clear
        </button>
      </div>
      {hint && <small class="hint">{hint}</small>}
      <SaveNote fb={fb} k={id} />
    </div>
  );
}

/** Largest value the server can read into its `u32` fields. */
const U32_MAX = 4_294_967_295;

/**
 * The typed value as a whole number the server can read. Empty, negative, fractional below 1,
 * too large for the server or not a number becomes 0, which the server refuses with its own
 * range message (rather than a message about the request's format).
 */
function wholeOrZero(raw: string): number {
  const v = raw.trim() === '' ? NaN : Number(raw);
  const n = Math.round(v);
  return Number.isFinite(v) && n >= 1 && n <= U32_MAX ? n : 0;
}

/** A whole number that saves on change; goes back to the stored value if refused. */
function NumberField(props: { id: string; label: string; value: number; fb: SaveFeedback | null; onSave: (n: number) => Promise<boolean> }) {
  const { id, label, value, fb, onSave } = props;
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);

  return (
    <div class="field">
      <label>
        <span>{label}</span>
        <input
          type="number"
          inputMode="numeric"
          min={1}
          step={1}
          data-testid={`setting-${id}`}
          value={text}
          onInput={(e) => setText(e.currentTarget.value)}
          onChange={async (e) => {
            const n = wholeOrZero(e.currentTarget.value);
            if (n === value) return setText(String(value));
            if (!(await onSave(n))) setText(String(value));
          }}
        />
      </label>
      <SaveNote fb={fb} k={id} />
    </div>
  );
}

/** An on/off setting shown as a switch. */
function Switch(props: { id: string; label: string; checked: boolean; fb: SaveFeedback | null; onSave: (v: boolean) => Promise<boolean> }) {
  const { id, label, checked, fb, onSave } = props;
  return (
    <div class="field">
      <label class="check">
        <input
          type="checkbox"
          role="switch"
          data-testid={`setting-${id}`}
          checked={checked}
          onChange={(e) => void onSave(e.currentTarget.checked)}
        />
        <span>{label}</span>
      </label>
      <SaveNote fb={fb} k={id} />
    </div>
  );
}

/** "Background faces": the share of the largest face under which a face is background. */
function RatioSlider({ value, fb, save }: { value: number; fb: SaveFeedback | null; save: Save }) {
  const [ratio, setRatio] = useState(value);
  useEffect(() => setRatio(value), [value]);

  return (
    <div class="field">
      <div class="slider">
        <label for="setting-bg-ratio">
          <span>Background faces</span>
        </label>
        <input
          id="setting-bg-ratio"
          type="range"
          data-testid="setting-bg-ratio"
          min={BG_RATIO_MIN}
          max={BG_RATIO_MAX}
          step={0.01}
          value={ratio}
          aria-valuetext={`${Math.round(ratio * 100)}%`}
          onInput={(e) => setRatio(Number(e.currentTarget.value))}
          onChange={async (e) => {
            const v = Math.round(Number(e.currentTarget.value) * 100) / 100;
            if (!(await save({ bg_face_ratio: v }, 'bg-ratio', 'Background faces saved.'))) setRatio(value);
          }}
        />
        <div class="slider-ends">
          <span>10%</span>
          <span class="mono">{Math.round(ratio * 100)}%</span>
          <span>60%</span>
        </div>
      </div>
      <small class="hint">Faces smaller than this share of the largest face in a photo count as background.</small>
      <SaveNote fb={fb} k="bg-ratio" />
    </div>
  );
}
