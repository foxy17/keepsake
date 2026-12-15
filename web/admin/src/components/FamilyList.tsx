import type { EventAdmin, FamilyPatch, FamilySummary, PersonSummary } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi } from '../api';
import { LinkList, type ShareData, useShareData } from './LinkList';
import { FamilyEditor } from './FamilyEditor';
import { FaceCrop, personName } from './PersonPage';
import './People.css';

export interface FamilyListProps {
  event: EventAdmin;
  families: FamilySummary[];
  /** Every person of the event (for the members' names and faces). */
  people: PersonSummary[];
  /** A family changed; the panel reloads its list. */
  onChange: () => void;
}

/** Suggested families to accept or dismiss, and accepted ones to name. */
export function FamilyList({ event, families, people, onChange }: FamilyListProps) {
  const api = useApi();
  const share = useShareData(event);
  const [edit, setEdit] = useState<FamilySummary>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const suggested = families.filter((f) => f.status === 'suggested');
  const accepted = families.filter((f) => f.status === 'accepted');
  const dismissed = families.filter((f) => f.status === 'dismissed');

  async function patch(familyId: number, p: FamilyPatch) {
    setBusy(true);
    setError(null);
    try {
      await api.patchFamily(event.id, familyId, p);
      onChange();
    } catch (e) {
      // The family may be gone or changed since the list was read: read it again, so the
      // next try acts on what is there now.
      setError(errorText(e));
      onChange();
    } finally {
      setBusy(false);
    }
  }

  const props = { event, people, busy, patch, share, setEdit };

  return (
    <div class="card families">
      <h2>Families</h2>
      {edit && <FamilyEditor family={edit} eventId={event.id} people={people} onClose={() => setEdit(undefined)} onSaved={onChange} />}
      <p class="muted small">
        Choose Create family above to group people yourself, or accept a suggestion. Edit a family to share photos by selfie.
      </p>
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
      {families.length === 0 && (
        <p class="muted people-empty" data-testid="families-empty">
          No families found yet.
        </p>
      )}
      {suggested.length > 0 && (
        <>
          <h3>Suggested</h3>
          <ul class="family-grid">
            {suggested.map((f) => (
              <FamilyCard key={f.id} family={f} {...props} />
            ))}
          </ul>
        </>
      )}
      {accepted.length > 0 && (
        <>
          <h3>Accepted</h3>
          <ul class="family-grid">
            {accepted.map((f) => (
              <FamilyCard key={f.id} family={f} {...props} />
            ))}
          </ul>
        </>
      )}
      {dismissed.length > 0 && (
        <details class="people-more" data-testid="families-dismissed">
          <summary>Dismissed suggestions ({dismissed.length})</summary>
          <ul class="family-grid">
            {dismissed.map((f) => (
              <FamilyCard key={f.id} family={f} {...props} />
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

function FamilyCard({
  event,
  family,
  people,
  busy,
  patch,
  share,
  setEdit,
}: {
  event: EventAdmin;
  family: FamilySummary;
  people: PersonSummary[];
  busy: boolean;
  patch: (id: number, p: FamilyPatch) => Promise<void>;
  share: ShareData;
  setEdit: (family: FamilySummary) => void;
}) {
  // Members merged away or regrouped since the list was read are left out.
  const members = family.person_ids.map((id) => people.find((p) => p.id === id)).filter((p): p is PersonSummary => !!p);
  const [name, setName] = useState(family.name ?? '');
  const editing = useRef(false);
  useEffect(() => {
    if (!editing.current) setName(family.name ?? '');
  }, [family.name]);

  function saveName() {
    editing.current = false;
    const next = name.trim();
    if (next === (family.name ?? '')) return;
    setName(next);
    void patch(family.id, { name: next || null });
  }

  return (
    <li class={`family-card ${family.status}`} data-testid="family-card" data-family-id={family.id} data-status={family.status}>
      <ul class="family-members">
        {members.map((p) => (
          <li key={p.id}>
            <FaceCrop eventId={event.id} faceId={p.cover_face_id} enlarge={personName(p)} />
            <span class="person-name">{personName(p)}</span>
          </li>
        ))}
      </ul>
      {family.status === 'accepted' ? (
        <>
          <label class="field">
            <span>Family name</span>
            <input
              type="text"
              data-testid="family-name"
              value={name}
              placeholder="For example, The Kapoors"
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
          <div class="row space">
            <span class="small">{family.selfie_access ? 'Selfie sharing on' : 'Selfie sharing off'}</span>
            <button type="button" class="btn small" disabled={busy} onClick={() => setEdit(family)}>Edit family</button>
          </div>
          <LinkList event={event} kind="family" targetId={family.id} share={share} />
        </>
      ) : (
        <div class="actions">
          <button type="button" class="btn small primary" disabled={busy} onClick={() => void patch(family.id, { status: 'accepted' })}>
            Accept
          </button>
          {family.status === 'suggested' && (
            <button type="button" class="btn small" disabled={busy} onClick={() => void patch(family.id, { status: 'dismissed' })}>
              Dismiss
            </button>
          )}
        </div>
      )}
    </li>
  );
}
