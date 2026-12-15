import type { FamilySummary, PersonSummary } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useState } from 'preact/hooks';
import { errorText, useApi } from '../api';
import { FaceCrop, personName } from './PersonPage';
import './FamilyEditor.css';

interface Props {
  eventId: number;
  people: PersonSummary[];
  family?: FamilySummary;
  onClose: () => void;
  onSaved: () => void;
}

export function FamilyEditor({ eventId, people, family, onClose, onSaved }: Props) {
  const api = useApi();
  const [name, setName] = useState(family?.name ?? '');
  const [ids, setIds] = useState(family?.person_ids ?? []);
  const [access, setAccess] = useState(family?.selfie_access ?? false);
  const [search, setSearch] = useState('');
  const [selectedOnly, setSelectedOnly] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const selected = new Set(ids);
  const visible = people.filter(p => !p.hidden || selected.has(p.id));
  const shown = visible.filter(p => (!selectedOnly || selected.has(p.id))
    && personName(p).toLowerCase().includes(search.trim().toLowerCase()));
  const hidden = visible.some(p => p.hidden);

  async function save() {
    setBusy(true);
    setError('');
    try {
      await api.saveFamily(eventId, { id: family?.id, name: name.trim(), person_ids: ids, selfie_access: access });
      onSaved();
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  return <Dialog title={family ? 'Edit family' : 'Create family'} onClose={() => !busy && onClose()}>
    <div class="family-editor">
      <label class="field">
        <span>Family name</span>
        <input data-autofocus value={name} maxLength={80} onInput={e => setName(e.currentTarget.value)} />
      </label>
      <div class="family-search">
        <input type="search" aria-label="Search people" placeholder="Search people" value={search} onInput={e => setSearch(e.currentTarget.value)} />
        <button class="btn small" aria-pressed={selectedOnly} onClick={() => setSelectedOnly(!selectedOnly)}>
          {selectedOnly ? 'All people' : 'Selected (' + ids.length + ')'}
        </button>
      </div>
      <div class="family-options" role="group" aria-label="Family members">
        {shown.map(p => <button key={p.id} data-person-id={p.id} disabled={busy} aria-pressed={selected.has(p.id)}
          onClick={() => setIds(selected.has(p.id) ? ids.filter(id => id !== p.id) : [...ids, p.id])}>
          <FaceCrop eventId={eventId} faceId={p.cover_face_id} />
          <span>{personName(p)}{p.hidden ? ' (hidden)' : ''}</span>
          {selected.has(p.id) && <b aria-hidden="true">✓</b>}
        </button>)}
        {!shown.length && <p class="muted">No people to show.</p>}
      </div>
      {hidden && <p class="error">Remove hidden members or unhide them in People before saving.</p>}
      <label class="check">
        <input type="checkbox" checked={access} disabled={busy} onChange={e => setAccess(e.currentTarget.checked)} />
        Share family photos by selfie
      </label>
      <p class="muted small">A guest who matches one member can see shared photos featuring any member. A photo of someone else can also match. Use a private link instead for sensitive photos.</p>
      {family && <p class="small">Member changes also update existing family links.</p>}
      {error && <p role="alert" class="error">{error}</p>}
      <div class="dialog-actions">
        <button class="btn" disabled={busy} onClick={onClose}>Cancel</button>
        <button class="btn primary" disabled={busy || !name.trim() || ids.length < 2 || hidden} onClick={save}>
          {busy ? 'Saving…' : family ? 'Save changes' : 'Create family'}
        </button>
      </div>
    </div>
  </Dialog>;
}
