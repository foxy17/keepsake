import type { EventAdmin, PersonSummary } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { useState } from 'preact/hooks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, type AdminApi } from '../api';
import { mockAdminApi } from '../mock';
import { PersonPage } from './PersonPage';

/** The page with a list that is read again on every change, like the People tab does. */
function Harness({ api, event, first, personId, onChange }: { api: AdminApi; event: EventAdmin; first: PersonSummary[]; personId: number; onChange: () => void }) {
  const [people, setPeople] = useState(first);
  const person = people.find((p) => p.id === personId)!;
  return (
    <PersonPage
      event={event}
      person={person}
      people={people}
      onBack={() => {}}
      onChange={() => {
        onChange();
        void api.people(event.id).then((l) => setPeople(l.people));
      }}
    />
  );
}

async function show(personId: number, api: AdminApi = mockAdminApi()) {
  const event = await api.event(1);
  const list = await api.people(1);
  const onChange = vi.fn();
  render(
    <ApiContext.Provider value={api}>
      <Harness api={api} event={event} first={list.people} personId={personId} onChange={onChange} />
    </ApiContext.Provider>,
  );
  return { api, event, onChange };
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('PersonPage', () => {
  it('renaming saves on blur', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchPerson');
    const { onChange } = await show(3, api);
    const name = screen.getByTestId('person-name') as HTMLInputElement;
    expect(name.value).toBe('Priya');
    fireEvent.blur(name);
    expect(patch).not.toHaveBeenCalled();

    fireEvent.focus(name);

    fireEvent.input(name, { target: { value: '  Priya Sharma ' } });
    expect(patch).not.toHaveBeenCalled();
    fireEvent.blur(name);
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, 3, { name: 'Priya Sharma' }));
    await waitFor(() => expect(onChange).toHaveBeenCalled());

    fireEvent.focus(name);

    fireEvent.input(name, { target: { value: '' } });
    fireEvent.blur(name);
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, 3, { name: null }));
  });

  it('filters ask the server with group, with and main_only', async () => {
    const api = mockAdminApi();
    const photos = vi.spyOn(api, 'personPhotos');
    await show(3, api);
    await waitFor(() =>
      expect(photos).toHaveBeenLastCalledWith(1, 3, expect.objectContaining({ group: 'any', with: [], mainOnly: true, offset: 0 })),
    );
    await waitFor(() => expect(screen.getAllByTestId('person-photo').length).toBeGreaterThan(0));
    expect((screen.getByLabelText('Main subject only') as HTMLInputElement).checked).toBe(true);

    fireEvent.click(screen.getByLabelText('Alone'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, 3, expect.objectContaining({ group: 'alone', with: [], mainOnly: true })));
    fireEvent.click(screen.getByLabelText('With others'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, 3, expect.objectContaining({ group: 'with_others' })));
    fireEvent.click(screen.getByLabelText('Group (5+)'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, 3, expect.objectContaining({ group: 'group' })));

    const together = screen.getByTestId('person-with');
    expect(within(together).queryByLabelText('Priya')).toBeNull();
    fireEvent.click(within(together).getByLabelText('Asha'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, 3, expect.objectContaining({ group: 'group', with: [1] })));
    fireEvent.click(within(together).getByLabelText('Rohan'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, 3, expect.objectContaining({ with: [1, 2] })));

    fireEvent.click(screen.getByLabelText('Main subject only'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, 3, expect.objectContaining({ with: [1, 2], mainOnly: false })));
  });

  it('moving faces out offers new, nobody and an existing person', async () => {
    const api = mockAdminApi();
    const split = vi.spyOn(api, 'splitFaces');
    const { onChange } = await show(3, api);
    await waitFor(() => expect(screen.getAllByTestId('person-face').length).toBeGreaterThan(3));
    const notThis = screen.getByTestId('person-not-this') as HTMLButtonElement;
    expect(notThis.disabled).toBe(true);
    const faceIds = () => screen.getAllByTestId('person-face').map((f) => Number(f.dataset.faceId));
    const tickFace = (i: number) => fireEvent.click(within(screen.getAllByTestId('person-face')[i]).getByRole('checkbox'));

    // Someone new
    const [a, b] = faceIds();
    tickFace(0);
    tickFace(1);
    fireEvent.click(notThis);
    let dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('Move 2 faces out of Priya?');
    expect(within(dialog).getByLabelText('Someone new')).toBeTruthy();
    expect(within(dialog).getByLabelText('Nobody')).toBeTruthy();
    expect(within(dialog).getByLabelText('Someone else')).toBeTruthy();
    fireEvent.click(within(dialog).getByLabelText('Someone new'));
    fireEvent.click(within(dialog).getByTestId('dialog-confirm'));
    await waitFor(() => expect(split).toHaveBeenCalledWith(1, { face_ids: [a, b], to: 'new' }));
    await waitFor(() => expect(faceIds()).not.toContain(a));
    expect(onChange).toHaveBeenCalled();

    // Nobody
    const [c] = faceIds();
    tickFace(0);
    fireEvent.click(screen.getByTestId('person-not-this'));
    dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByLabelText('Nobody'));
    fireEvent.click(within(dialog).getByTestId('dialog-confirm'));
    await waitFor(() => expect(split).toHaveBeenLastCalledWith(1, { face_ids: [c], to: 'nobody' }));
    await waitFor(() => expect(faceIds()).not.toContain(c));

    // Someone already there: Kabir
    const [d] = faceIds();
    tickFace(0);
    fireEvent.click(screen.getByTestId('person-not-this'));
    dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByLabelText('Someone else'));
    const confirm = within(dialog).getByTestId('dialog-confirm') as HTMLButtonElement;
    const who = within(dialog).getByTestId('split-person') as HTMLSelectElement;
    expect(Array.from(who.options).some((o) => o.textContent === 'Priya')).toBe(false);
    expect(confirm.disabled).toBe(true);
    fireEvent.change(who, { target: { value: '4' } });
    expect(confirm.disabled).toBe(false);
    fireEvent.click(confirm);
    await waitFor(() => expect(split).toHaveBeenLastCalledWith(1, { face_ids: [d], to: 'person', person_id: 4 }));
    await waitFor(() => expect(faceIds()).not.toContain(d));
    await waitFor(() => expect(document.activeElement?.textContent).toBe('Faces'));
  });

  it('face ticks are labelled by place and belong to their page', async () => {
    const api = mockAdminApi();
    const total = (await api.personFaces(1, 1)).total;
    expect(total).toBeGreaterThan(60);
    await show(1, api);
    await waitFor(() => expect(screen.getAllByTestId('person-face')).toHaveLength(60));
    const boxes = () => screen.getAllByTestId('person-face').map((f) => within(f).getByRole('checkbox') as HTMLInputElement);
    expect(boxes()[0].getAttribute('aria-label')).toBe(`Face 1 of ${total}`);
    fireEvent.click(boxes()[0]);
    expect((screen.getByTestId('person-not-this') as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getAllByRole('button', { name: 'Next →' }).at(-1)!);
    await waitFor(() => expect(boxes()[0].getAttribute('aria-label')).toBe(`Face 61 of ${total}`));
    expect(boxes().some((b) => b.checked)).toBe(false);
    fireEvent.click(screen.getAllByRole('button', { name: '← Previous' }).at(-1)!);
    await waitFor(() => expect(boxes()[0].getAttribute('aria-label')).toBe(`Face 1 of ${total}`));
    expect(boxes()[0].checked).toBe(false);
    expect((screen.getByTestId('person-not-this') as HTMLButtonElement).disabled).toBe(true);
  });

  it('marks one of the couple', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchPerson');
    const { onChange } = await show(3, api);
    const couple = screen.getByLabelText('One of the couple') as HTMLInputElement;
    expect(couple.checked).toBe(false);
    fireEvent.click(couple);
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, 3, { is_couple: true }));
    await waitFor(() => expect(onChange).toHaveBeenCalled());
    await waitFor(() => expect((screen.getByLabelText('One of the couple') as HTMLInputElement).checked).toBe(true));
  });

  it('the couple box keeps its tick while the server answers, and goes back on a refusal', async () => {
    const api = mockAdminApi();
    let answer: (ok: boolean) => void = () => {};
    const real = api.patchPerson.bind(api);
    vi.spyOn(api, 'patchPerson').mockImplementation(
      (ev, id, p) =>
        new Promise((resolve, reject) => {
          answer = (ok) => (ok ? resolve(real(ev, id, p)) : reject(new Error('refused')));
        }),
    );
    await show(3, api);
    const couple = () => screen.getByLabelText('One of the couple') as HTMLInputElement;
    fireEvent.click(couple());
    await new Promise((r) => setTimeout(r, 20));
    expect(couple().checked, 'no flip back while waiting').toBe(true);
    answer(true);
    await waitFor(() => expect(couple().disabled).toBe(false));
    expect(couple().checked).toBe(true);

    fireEvent.click(couple());
    await new Promise((r) => setTimeout(r, 20));
    expect(couple().checked).toBe(false);
    answer(false);
    await waitFor(() => expect(couple().checked, 'back after a refusal').toBe(true));
  });

  it('the hide dialog asks its question once', async () => {
    const said = 'They move to Hidden people. You can show them again at any time.';
    await show(5);
    fireEvent.click(screen.getByTestId('person-hide'));
    let dialog = await screen.findByRole('dialog');
    expect(dialog.textContent?.split('Hide this person?')).toHaveLength(2);
    expect(dialog.querySelector('p')?.textContent).toBe(said);
    cleanup();

    await show(3);
    fireEvent.click(screen.getByTestId('person-hide'));
    dialog = await screen.findByRole('dialog');
    expect(dialog.querySelector('p')?.textContent).toBe(`Hide Priya? ${said}`);
  });

  it('hiding asks first', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchPerson');
    await show(3, api);
    fireEvent.click(screen.getByTestId('person-hide'));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByTestId('dialog-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(patch).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('person-hide'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('dialog-confirm'));
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, 3, { hidden: true }));
    await waitFor(() => expect(screen.getByTestId('person-hide').textContent).toBe('Show this person'));
    fireEvent.click(screen.getByTestId('person-hide'));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, 3, { hidden: false }));
  });
});
