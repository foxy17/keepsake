import { Enlarge } from './Enlarge';
import type { EventAdmin, MergeSuggestion, PeopleList, PersonSummary } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useContext, useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, errorText, ModelsContext, useApi, usePoll } from '../api';
import { plural } from '../lib/format';
import { FamilyEditor } from './FamilyEditor';
import { FamilyList } from './FamilyList';
import { FaceCrop, PersonPage, personName } from './PersonPage';
import './People.css';

export interface PeoplePanelProps {
  event: EventAdmin;
}

/** How often the list is read again while a regroup runs. */
const REGROUP_POLL_MS = 2000;

/** A merge waiting for the owner's yes: `into` is kept, `from` join it. */
interface PendingMerge {
  into: PersonSummary;
  from: number[];
}

/** Faces start a person only once their photos are analysed (an event indexed by an earlier release). */
export const ANALYSE_FIRST = 'Run Analyse photos on the Indexing tab to group people.';

function actionError(e: unknown): string {
  if (e instanceof ApiError && e.code === 'people_off') return 'People grouping is turned off in Event settings.';
  return errorText(e);
}

/**
 * The event page's People tab: the people found in the photos, merge suggestions, families and
 * share links. Owner-only.
 */
export function PeoplePanel({ event }: PeoplePanelProps) {
  const galleryOnly = useContext(ModelsContext)?.state === 'gallery_only';
  const api = useApi();
  const list = usePoll(() => api.people(event.id), (l) => (l?.regrouping ? REGROUP_POLL_MS : null), [api, event.id]);
  const [openId, setOpenId] = useState<number | null>(null);
  const [creatingFamily, setCreatingFamily] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const [picked, setPicked] = useState<number[]>([]);
  const [pending, setPending] = useState<PendingMerge | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // After a merge the picked cards are gone: focus goes to the section heading.
  const headingRef = useRef<HTMLHeadingElement>(null);
  const [focusTick, setFocusTick] = useState(0);
  useEffect(() => {
    if (focusTick > 0) headingRef.current?.focus();
  }, [focusTick]);

  const data: PeopleList | undefined = list.data;
  const people = data?.people ?? [];
  const unanalysed = (event.unanalysed_count ?? 0) > 0;
  const byId = (id: number) => people.find((p) => p.id === id);

  async function run(work: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(actionError(e));
    } finally {
      setBusy(false);
    }
  }

  const regroup = () => run(async () => list.set(await api.regroupPeople(event.id)));

  const merge = (m: PendingMerge) =>
    run(async () => {
      try {
        await api.mergePeople(event.id, m.into.id, m.from);
      } catch (e) {
        // Refused (422) or gone: the list may be out of date, so read it again.
        list.reload();
        throw e;
      }
      setSelecting(false);
      setPicked([]);
      list.reload();
      setFocusTick((n) => n + 1);
    });

  const distinct = (s: MergeSuggestion) =>
    run(async () => {
      await api.markDistinct(event.id, s.a, s.b);
      list.reload();
    });

  // A person page, while its person is still there (a regroup or a merge may take it away).
  const open = openId != null ? byId(openId) : undefined;
  if (open && data) {
    return (
      <PersonPage
        key={open.id}
        event={event}
        person={open}
        people={people}
        onBack={() => setOpenId(null)}
        onChange={() => list.reload()}
      />
    );
  }

  if (list.error && !data) {
    return (
      <div class="card">
        <p class="error">{actionError(list.error)}</p>
      </div>
    );
  }
  if (!data) {
    return (
      <div class="card">
        <p class="muted">Loading people…</p>
      </div>
    );
  }

  const shown = people.filter((p) => !p.hidden);
  const hidden = people.filter((p) => p.hidden);
  // Only people still on the list: a refresh may have merged some away.
  const chosen = picked.filter((id) => byId(id));
  const keeper = chosen.length > 0 ? byId(chosen[0]) : undefined;
  const suggestions = data.suggestions.filter((s) => byId(s.a) && byId(s.b));

  function pick(id: number) {
    setPicked((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
  }

  const card = (p: PersonSummary) => {
    const at = chosen.indexOf(p.id);
    return (
      <li key={p.id} class="view-anchor">
        <button
          type="button"
          class={'person-card' + (at >= 0 ? ' selected' : '')}
          data-testid="person-card"
          data-person-id={p.id}
          aria-pressed={selecting ? at >= 0 : undefined}
          onClick={() => (selecting ? pick(p.id) : setOpenId(p.id))}
        >
          <FaceCrop eventId={event.id} faceId={p.cover_face_id} />
          {selecting && at >= 0 && <span class="person-pick">{at === 0 ? 'Kept' : at + 1}</span>}
          <span class="person-name">
            <span class="person-name-text">{personName(p)}</span>
            {p.is_couple && <span class="badge">Couple</span>}
          </span>
          <span class="muted small">{plural(p.photo_count, 'photo')}</span>
        </button>
        {p.cover_face_id != null && <Enlarge src={api.faceCropUrl(event.id, p.cover_face_id)} name={personName(p)} />}
      </li>
    );
  };

  return (
    <div class="people-panel">
      <div class="card">
        <div class="row space">
          <h2 ref={headingRef} tabIndex={-1}>
            People
          </h2>
          <div class="actions">
            {people.filter(p => !p.hidden).length > 1 && <button type="button" class="btn small" disabled={busy || data.regrouping}
              onClick={() => setCreatingFamily(true)}>Create family</button>}
            {people.length > 1 && (
              <button
                type="button"
                class="btn small"
                data-testid="people-select"
                aria-pressed={selecting}
                onClick={() => {
                  setSelecting(!selecting);
                  setPicked([]);
                }}
              >
                {selecting ? 'Cancel merge' : 'Merge people'}
              </button>
            )}
            <button type="button" class="btn small" data-testid="people-regroup" disabled={galleryOnly || busy || data.regrouping} onClick={() => void regroup()}>
              {data.regrouping ? 'Grouping…' : 'Regroup'}
            </button>
          </div>
        </div>
        <p class="status-line people-status" role="status">
          {data.regrouping && (
            <>
              <span class="spinner" aria-hidden="true" />
              Grouping faces into people. This page updates when it is done.
            </>
          )}
        </p>
        {!galleryOnly && unanalysed && people.length > 0 && (
          <p class="note small" data-testid="people-analyse">
            {ANALYSE_FIRST}
          </p>
        )}
        {data.ungrouped_faces > 0 && (
          <p class="muted small" data-testid="people-ungrouped">
            {data.ungrouped_faces === 1
              ? '1 face is not in any group'
              : `${data.ungrouped_faces.toLocaleString('en')} faces are not in any group`}
          </p>
        )}
        {error && (
          <p class="error" role="alert">
            {error}
          </p>
        )}

        {selecting && (
          <div class="selection-bar people-merge-bar">
            <span class="small">Pick the people to merge. The first one you pick is kept.</span>
            <button
              type="button"
              class="btn small primary"
              data-testid="people-merge"
              disabled={busy || chosen.length < 2}
              onClick={() => keeper && setPending({ into: keeper, from: chosen.slice(1) })}
            >
              Merge
            </button>
            <span class="selection-count">{chosen.length > 0 ? `${chosen.length.toLocaleString('en')} selected` : ''}</span>
          </div>
        )}

        {people.length === 0 ? (
          <p class="muted people-empty" data-testid="people-empty">
            {galleryOnly ? 'No people found. Group faces on your processing computer before exporting the gallery.'
              : unanalysed || (event.face_count > 0 && !data.regrouping)
              ? ANALYSE_FIRST
              : 'No people yet. People appear here once the photos are indexed and grouped.'}
          </p>
        ) : (
          <ul class="people-grid" data-testid="people-grid">
            {shown.map(card)}
          </ul>
        )}

        {hidden.length > 0 && (
          <details class="people-more" data-testid="people-hidden">
            <summary>Hidden people ({hidden.length})</summary>
            <ul class="people-grid">{hidden.map(card)}</ul>
          </details>
        )}
      </div>

      {suggestions.length > 0 && (
        <div class="card">
          <h2>Maybe the same person</h2>
          <ul class="suggestions">
            {suggestions.map((s) => {
              const a = byId(s.a)!;
              const b = byId(s.b)!;
              return (
                <li key={`${s.a}-${s.b}`} class="suggestion" data-testid="merge-suggestion">
                  <span class="suggestion-faces">
                    <FaceCrop eventId={event.id} faceId={a.cover_face_id} enlarge={personName(a)} />
                    <FaceCrop eventId={event.id} faceId={b.cover_face_id} enlarge={personName(b)} />
                  </span>
                  <span class="suggestion-names">
                    {personName(a)} and {personName(b)}
                  </span>
                  <span class="actions">
                    <button type="button" class="btn small primary" disabled={busy} onClick={() => setPending({ into: a, from: [b.id] })}>
                      Same person
                    </button>
                    <button type="button" class="btn small" disabled={busy} onClick={() => void distinct(s)}>
                      Different people
                    </button>
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {creatingFamily && <FamilyEditor eventId={event.id} people={people} onClose={() => setCreatingFamily(false)} onSaved={list.reload} />}
      <FamilyList event={event} families={data.families} people={people} onChange={() => list.reload()} />

      {pending && (
        <Dialog title="Merge people?" onClose={() => setPending(null)}>
          <p>
            Merge {(pending.from.length + 1).toLocaleString('en')} people into {pending.into.name ?? 'one person'}?
          </p>
          <p class="muted small">Their faces and photos join one person. Use Not this person on the person's page to move faces back out.</p>
          <div class="dialog-actions">
            <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={() => setPending(null)}>
              Cancel
            </button>
            <button
              type="button"
              class="btn danger"
              data-testid="dialog-confirm"
              onClick={() => {
                const m = pending;
                setPending(null);
                void merge(m);
              }}
            >
              Merge
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
