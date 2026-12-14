import { Enlarge } from './Enlarge';
import type { EventAdmin, PersonGroupFilter, PersonSummary, SplitRequest, SplitTo } from '@photofinder/shared';
import { AddToFolder, toggleId } from './ShareFolders';
import { Dialog } from '@photofinder/shared/navigation';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { plural } from '../lib/format';
import { LinkList, useShareData } from './LinkList';
import './People.css';

export interface PersonPageProps {
  event: EventAdmin;
  person: PersonSummary;
  /** Every person of the event (for "Together with…" and moving faces to someone else). */
  people: PersonSummary[];
  /** Back to the grid of people. */
  onBack: () => void;
  /** The person or the people changed; the panel reloads its list. */
  onChange: () => void;
}

/** A person's name as the owner reads it: "Unnamed" until they give one. */
export function personName(p: PersonSummary | undefined): string {
  return p?.name ?? 'Unnamed';
}

/**
 * A square face picture. A person can be left with no face (a pinned person whose faces all moved
 * away): then a plain placeholder keeps the grid's shape.
 */
export function FaceCrop({ eventId, faceId, class: cls = 'face-crop', enlarge }: { eventId: number; faceId: number | null; class?: string; enlarge?: string }) {
  const api = useApi();
  if (faceId == null) return <span class={`${cls} face-empty`} data-testid="face-placeholder" aria-hidden="true" />;
  const src = api.faceCropUrl(eventId, faceId);
  const image = <img class={cls} src={src} alt="" loading="lazy" draggable={false} />;
  return enlarge ? <Enlarge src={src} name={enlarge}>{image}</Enlarge> : image;
}

const PAGE = 60;

const GROUPS: { value: PersonGroupFilter; label: string }[] = [
  { value: 'any', label: 'Any' },
  { value: 'alone', label: 'Alone' },
  { value: 'with_others', label: 'With others' },
  { value: 'group', label: 'Group (5+)' },
];

/** One person: name, hide, couple, their photos with filters, and their faces. */
export function PersonPage({ event, person, people, onBack, onChange }: PersonPageProps) {
  const api = useApi();
  const share = useShareData(event);
  const [name, setName] = useState(person.name ?? '');
  const editing = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmHide, setConfirmHide] = useState(false);

  // Someone else (a regroup, a merge) may rename the person while the page is open.
  useEffect(() => {
    if (!editing.current) setName(person.name ?? '');
  }, [person.name]);

  // "One of the couple" as the owner set it, until the list read again agrees (or the server
  // refuses). Not while a change is on its way: a list read for an earlier change may still agree
  // with this one by chance and then be replaced.
  const [couple, setCouple] = useState<boolean | null>(null);
  useEffect(() => {
    // Only the value this render saw: an effect that runs late must not drop a newer choice.
    if (couple !== null && !busy && person.is_couple === couple) setCouple((c) => (c === couple ? null : c));
  }, [person.is_couple, couple, busy]);

  /** Sends the change; whether the server took it. */
  async function patch(p: Parameters<typeof api.patchPerson>[2]): Promise<boolean> {
    setBusy(true);
    setError(null);
    try {
      await api.patchPerson(event.id, person.id, p);
      onChange();
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  function saveName() {
    editing.current = false;
    const next = name.trim();
    if (next === (person.name ?? '')) return;
    setName(next);
    void patch({ name: next || null });
  }

  return (
    <div class="person-page">
      <button type="button" class="btn small ghost" data-testid="person-back" onClick={onBack}>
        ← All people
      </button>

      <div class="card person-head">
        <FaceCrop eventId={event.id} faceId={person.cover_face_id} class="face-crop large" enlarge={personName(person)} />
        <div class="person-head-body">
          <label class="field">
            <span>Name</span>
            <input
              type="text"
              data-testid="person-name"
              value={name}
              placeholder="Unnamed"
              maxLength={80}
              autocomplete="off"
              onFocus={() => (editing.current = true)}
              onInput={(e) => setName(e.currentTarget.value)}
              onBlur={saveName}
              onKeyDown={(e) => {
                if (e.key === 'Enter') e.currentTarget.blur();
              }}
            />
          </label>
          <p class="muted small">
            {plural(person.photo_count, 'photo')} · {plural(person.face_count, 'face')}
            {person.face_count === 0 && '. Every face was moved to someone else.'}
          </p>
          <div class="person-toggles">
            <label class="check">
              <input
                type="checkbox"
                data-testid="person-couple"
                checked={couple ?? person.is_couple}
                disabled={busy}
                onChange={(e) => {
                  const on = e.currentTarget.checked;
                  setCouple(on);
                  void patch({ is_couple: on }).then((ok) => {
                    if (!ok) setCouple(null);
                  });
                }}
              />
              One of the couple
            </label>
            <button
              type="button"
              class="btn small"
              data-testid="person-hide"
              disabled={busy}
              onClick={() => (person.hidden ? void patch({ hidden: false }) : setConfirmHide(true))}
            >
              {person.hidden ? 'Show this person' : 'Hide this person'}
            </button>
          </div>
          {person.hidden && <p class="note small">This person is hidden. They are listed under Hidden people.</p>}
          {error && (
            <p class="error" role="alert">
              {error}
            </p>
          )}
        </div>
      </div>
      {confirmHide && (
        <Dialog title="Hide this person?" onClose={() => setConfirmHide(false)}>
          <p>{person.name ? `Hide ${person.name}? ` : ''}They move to Hidden people. You can show them again at any time.</p>
          <div class="dialog-actions">
            <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={() => setConfirmHide(false)}>
              Cancel
            </button>
            <button
              type="button"
              class="btn danger"
              data-testid="dialog-confirm"
              onClick={() => {
                setConfirmHide(false);
                void patch({ hidden: true });
              }}
            >
              Hide
            </button>
          </div>
        </Dialog>
      )}

      <PersonPhotos key={person.id} event={event} person={person} people={people} />
      <PersonFaces event={event} person={person} people={people} onChange={onChange} />

      <div class="card">
        <LinkList event={event} kind="person" targetId={person.id} share={share} />
      </div>
    </div>
  );
}

/** The person's photos with the Alone / With others / Group, "Together with…" and main subject filters. */
function PersonPhotos({ event, person, people }: { event: EventAdmin; person: PersonSummary; people: PersonSummary[] }) {
  const api = useApi();
  const [picks, setPicks] = useState<number[]>([]);
  const [group, setGroup] = useState<PersonGroupFilter>('any');
  const [together, setTogether] = useState<number[]>([]);
  const [mainOnly, setMainOnly] = useState(true);
  const [offset, setOffset] = useState(0);
  const others = people.filter((p) => p.id !== person.id && !p.hidden);
  // Someone picked may have been merged away since.
  const withIds = together.filter((id) => others.some((p) => p.id === id));
  const withKey = withIds.join(',');

  const page = usePoll(
    () => api.personPhotos(event.id, person.id, { group, with: withIds, mainOnly, offset, limit: PAGE }),
    () => null,
    [api, event.id, person.id, person.photo_count, person.face_count, group, withKey, mainOnly, offset],
  );
  const items = page.data?.items ?? [];
  const total = page.data?.total ?? 0;

  function toggleWith(id: number) {
    setTogether((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id].sort((a, b) => a - b)));
    setOffset(0);
  }

  return (
    <div class="card">
      <h2>Photos</h2>
      <div class="person-filters">
        <fieldset class="people-segmented" data-testid="person-group">
          <legend class="people-sr-only">Who else is in the photo</legend>
          {GROUPS.map((g) => (
            <label key={g.value} class={group === g.value ? 'on' : ''}>
              <input
                type="radio"
                name={`person-group-${person.id}`}
                value={g.value}
                checked={group === g.value}
                onChange={() => {
                  setGroup(g.value);
                  setOffset(0);
                }}
              />
              {g.label}
            </label>
          ))}
        </fieldset>
        <details class="person-with" data-testid="person-with">
          <summary>Together with…{withIds.length > 0 && ` (${withIds.length})`}</summary>
          {others.length === 0 ? (
            <p class="muted small">There is nobody else yet.</p>
          ) : (
            <ul>
              {others.map((p) => (
                <li class="row" key={p.id}>
                  <FaceCrop eventId={event.id} faceId={p.cover_face_id} class="face-crop tiny" enlarge={personName(p)} />
                  <label class="check">
                    <input type="checkbox" checked={withIds.includes(p.id)} onChange={() => toggleWith(p.id)} />
                    {personName(p)}
                  </label>
                </li>
              ))}
            </ul>
          )}
        </details>
        <label class="check">
          <input
            type="checkbox"
            checked={mainOnly}
            onChange={(e) => {
              setMainOnly(e.currentTarget.checked);
              setOffset(0);
            }}
          />
          Main subject only
        </label>
      </div>

      {page.error && !page.data ? (
        <p class="error">{errorText(page.error)}</p>
      ) : !page.data ? (
        <p class="muted small">Loading photos…</p>
      ) : items.length === 0 ? (
        <p class="muted people-empty" data-testid="person-photos-empty">
          No photos match these filters.
        </p>
      ) : (
        <>
          <p class="muted small" data-testid="person-photos-total">
            {plural(total, 'photo')}
          </p>
          <div class="row share-folder-actions">
            <AddToFolder eventId={event.id} ids={picks} onDone={() => setPicks([])} />
            <button class="btn small ghost" onClick={() => setPicks([...new Set([...picks, ...items.filter((p) => !p.excluded).map((p) => p.id)])])}>Select page</button>
            {picks.length > 0 && <button class="btn small ghost" onClick={() => setPicks([])}>Clear ({picks.length})</button>}
          </div>
          <ul class="person-photos">
            {items.map((ph) => (
              <li key={ph.id} class="person-photo" data-testid="person-photo">
                <button class="thumb folder-pick" type="button" aria-pressed={picks.includes(ph.id)} disabled={ph.excluded}
                  title={ph.excluded ? 'Not shared' : ph.rel_path}
                  onClick={() => setPicks(toggleId(picks, ph.id))}>
                  <img src={api.eventPhotoThumbUrl(event.id, ph.id)} alt={ph.rel_path} loading="lazy" draggable={false} />
                </button>
                <Enlarge eventId={event.id} id={ph.id} name={ph.rel_path} page={() => items.map(item => item.id)} />
              </li>
            ))}
          </ul>
          <Pager offset={offset} total={total} next={page.data.next_offset} onOffset={setOffset} />
        </>
      )}
    </div>
  );
}

function Pager({ offset, total, next, onOffset }: { offset: number; total: number; next: number | null; onOffset: (o: number) => void }) {
  if (total <= PAGE) return null;
  return (
    <div class="row pager people-pager">
      <button type="button" class="btn small ghost" disabled={offset === 0} onClick={() => onOffset(Math.max(0, offset - PAGE))}>
        ← Previous
      </button>
      <span class="muted small nowrap">
        {offset + 1}–{Math.min(offset + PAGE, total)} of {total}
      </span>
      <button type="button" class="btn small ghost" disabled={next == null} onClick={() => next != null && onOffset(next)}>
        Next →
      </button>
    </div>
  );
}

/** The person's faces, to pick wrong ones and move them to someone new, nobody or someone else. */
function PersonFaces({
  event,
  person,
  people,
  onChange,
}: {
  event: EventAdmin;
  person: PersonSummary;
  people: PersonSummary[];
  onChange: () => void;
}) {
  const api = useApi();
  const [offset, setOffset] = useState(0);
  const [picked, setPicked] = useState<Set<number>>(() => new Set());
  const [moving, setMoving] = useState(false);
  const [to, setTo] = useState<SplitTo>('new');
  const [target, setTarget] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const page = usePoll(
    () => api.personFaces(event.id, person.id, { offset, limit: PAGE }),
    () => null,
    [api, event.id, person.id, person.face_count, offset],
  );
  // Ticks belong to the page they were made on.
  useEffect(() => setPicked(new Set()), [offset]);
  // After a move the ticked faces are gone: focus goes to the section heading.
  const headingRef = useRef<HTMLHeadingElement>(null);
  const [focusTick, setFocusTick] = useState(0);
  useEffect(() => {
    if (focusTick > 0) headingRef.current?.focus();
  }, [focusTick]);
  const items = page.data?.items ?? [];
  const total = page.data?.total ?? 0;
  const chosen = items.filter((f) => picked.has(f.face_id)).map((f) => f.face_id);
  const others = people.filter((p) => p.id !== person.id);

  // The last page can empty out after a move: step back to one that has faces.
  useEffect(() => {
    const d = page.data;
    if (d && d.items.length === 0 && offset > 0) setOffset(Math.max(0, Math.floor((d.total - 1) / PAGE) * PAGE));
  }, [page.data]);

  function toggle(id: number) {
    setPicked((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  async function move() {
    if (busy || chosen.length === 0) return;
    const body: SplitRequest = { face_ids: chosen, to };
    if (to === 'person') body.person_id = Number(target);
    setMoving(false);
    setBusy(true);
    setError(null);
    try {
      await api.splitFaces(event.id, body);
      setPicked(new Set());
      page.reload();
      onChange();
      setFocusTick((n) => n + 1);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const n = chosen.length;
  const ready = to !== 'person' || target !== '';

  return (
    <div class="card">
      <div class="row space">
        <h2 ref={headingRef} tabIndex={-1}>
          Faces
        </h2>
        <button
          type="button"
          class="btn small"
          data-testid="person-not-this"
          disabled={busy || n === 0}
          onClick={() => {
            setTo('new');
            setTarget('');
            setMoving(true);
          }}
        >
          Not this person
        </button>
      </div>
      <p class="muted small">Tick the faces that belong to someone else, then choose Not this person.</p>
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
      {page.error && !page.data ? (
        <p class="error">{errorText(page.error)}</p>
      ) : !page.data ? (
        <p class="muted small">Loading faces…</p>
      ) : items.length === 0 ? (
        <p class="muted people-empty">No faces left in this person.</p>
      ) : (
        <>
          <ul class="face-grid">
            {items.map((f, i) => {
              const on = picked.has(f.face_id);
              return (
                <li key={f.face_id} class={'face-tile' + (on ? ' selected' : '')} data-testid="person-face" data-face-id={f.face_id}>
                  <label>
                    <FaceCrop eventId={event.id} faceId={f.face_id} />
                    <input type="checkbox" checked={on} aria-label={`Face ${(offset + i + 1).toLocaleString('en')} of ${total.toLocaleString('en')}`} onChange={() => toggle(f.face_id)} />
                  </label>
                  <Enlarge eventId={event.id} id={f.photo_id} name={'photo for face ' + (offset + i + 1)} />
                </li>
              );
            })}
          </ul>
          <Pager offset={offset} total={total} next={page.data.next_offset} onOffset={setOffset} />
        </>
      )}
      {moving && (
        <Dialog title="Not this person" onClose={() => setMoving(false)}>
          <p>
            {n === 1 ? 'Move 1 face' : `Move ${n.toLocaleString('en')} faces`} out of {person.name ?? 'this person'}?
          </p>
          <fieldset class="split-choices">
            <legend class="people-sr-only">Who are they?</legend>
            <label class="check">
              <input type="radio" name="split-to" checked={to === 'new'} onChange={() => setTo('new')} />
              Someone new
            </label>
            <label class="check">
              <input type="radio" name="split-to" checked={to === 'nobody'} onChange={() => setTo('nobody')} />
              Nobody
            </label>
            <label class="check">
              <input type="radio" name="split-to" checked={to === 'person'} onChange={() => setTo('person')} />
              Someone else
            </label>
            <select
              data-testid="split-person"
              aria-label="Who these faces are"
              value={target}
              disabled={to !== 'person'}
              onChange={(e) => setTarget(e.currentTarget.value)}
            >
              <option value="">Choose a person</option>
              {others.map((p) => (
                <option key={p.id} value={String(p.id)}>
                  {p.name ?? `Unnamed (${plural(p.photo_count, 'photo')})`}
                </option>
              ))}
            </select>
          </fieldset>
          <div class="dialog-actions">
            <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={() => setMoving(false)}>
              Cancel
            </button>
            <button type="button" class="btn danger" data-testid="dialog-confirm" disabled={!ready} onClick={() => void move()}>
              Move faces
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
