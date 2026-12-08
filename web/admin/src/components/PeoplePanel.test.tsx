import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, ApiError, type AdminApi } from '../api';
import { mockAdminApi } from '../mock';
import { PeoplePanel } from './PeoplePanel';

async function show(api: AdminApi = mockAdminApi()) {
  const event = await api.event(1);
  render(
    <ApiContext.Provider value={api}>
      <PeoplePanel event={event} />
    </ApiContext.Provider>,
  );
  return { api, event };
}

const grid = () => screen.getByTestId('people-grid');
const cards = () => within(grid()).getAllByTestId('person-card');
const card = (id: number) => cards().find((c) => c.dataset.personId === String(id))!;

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('PeoplePanel', () => {
  it('shows people with counts and hides hidden ones', async () => {
    const api = mockAdminApi();
    const list = await api.people(1);
    await show(api);
    await waitFor(() => expect(cards()).toHaveLength(9));
    const asha = list.people.find((p) => p.name === 'Asha')!;
    expect(card(asha.id).textContent).toContain('Asha');
    expect(card(asha.id).textContent).toContain(`${asha.photo_count} photos`);
    expect(card(asha.id).querySelector('img')?.getAttribute('src')).toMatch(/^data:image\/svg\+xml/);
    expect(card(5).textContent).toContain('Unnamed');
    expect(grid().textContent).not.toContain('Photographer');

    const hidden = screen.getByTestId('people-hidden') as HTMLDetailsElement;
    expect(hidden.open).toBe(false);
    expect(hidden.querySelector('summary')?.textContent).toBe('Hidden people (1)');
    expect(within(hidden).getAllByTestId('person-card')).toHaveLength(1);
    expect(hidden.textContent).toContain('Photographer');
  });

  it("keeps a card's name and its Couple badge apart, so neither breaks mid-word", async () => {
    const api = mockAdminApi();
    const list = await api.people(1);
    await show(api);
    await waitFor(() => expect(cards()).toHaveLength(9));
    const asha = list.people.find((p) => p.name === 'Asha')!;
    const row = card(asha.id).querySelector('.person-name')!;
    const text = row.querySelector('.person-name-text');
    const badge = row.querySelector('.badge');
    expect(text?.textContent).toBe('Asha');
    expect(badge?.textContent).toBe('Couple');
    expect(text?.contains(badge!)).toBe(false);
    expect(badge?.parentElement).toBe(row);
    // Without the badge, the name still has its own element.
    expect(card(5).querySelector('.person-name .person-name-text')?.textContent).toBe('Unnamed');
    expect(card(5).querySelector('.person-name .badge')).toBeNull();
  });

  it('draws a placeholder for a person with no faces left', async () => {
    const base = mockAdminApi();
    const list = await base.people(1);
    const api = mockAdminApi({
      people: async () => ({
        ...list,
        people: list.people.map((p) => (p.id === 4 ? { ...p, face_count: 0, photo_count: 0, cover_face_id: null } : p)),
      }),
    });
    await show(api);
    await waitFor(() => expect(cards()).toHaveLength(9));
    expect(card(4).querySelector('img')).toBeNull();
    expect(card(4).querySelector('[data-testid="face-placeholder"]')).not.toBeNull();
    expect(card(4).textContent).toContain('0 photos');
  });

  it('merge keeps the first picked person', async () => {
    const api = mockAdminApi();
    const merge = vi.spyOn(api, 'mergePeople');
    await show(api);
    await waitFor(() => expect(cards()).toHaveLength(9));
    fireEvent.click(screen.getByTestId('people-select'));
    const mergeBtn = screen.getByTestId('people-merge') as HTMLButtonElement;
    expect(mergeBtn.disabled).toBe(true);
    fireEvent.click(card(4)); // Kabir first: he is kept
    fireEvent.click(card(3));
    fireEvent.click(card(7));
    expect(card(4).textContent).toContain('Kept');
    expect(mergeBtn.disabled).toBe(false);

    fireEvent.click(mergeBtn);
    const dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('Merge 3 people into Kabir?');
    fireEvent.click(within(dialog).getByTestId('dialog-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(merge).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('people-merge'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('dialog-confirm'));
    await waitFor(() => expect(merge).toHaveBeenCalledWith(1, 4, [3, 7]));
    await waitFor(() => expect(cards()).toHaveLength(7));
    expect(screen.queryByTestId('people-merge')).toBeNull();
    await waitFor(() => expect(document.activeElement?.textContent).toBe('People'));
  });

  it('a refused merge says why and reads the list again', async () => {
    const api = mockAdminApi({
      mergePeople: async () => {
        throw new ApiError(422, 'invalid', 'Those people cannot be merged.');
      },
    });
    const people = vi.spyOn(api, 'people');
    await show(api);
    await waitFor(() => expect(cards()).toHaveLength(9));
    const before = people.mock.calls.length;
    fireEvent.click(screen.getByTestId('people-select'));
    fireEvent.click(card(4));
    fireEvent.click(card(3));
    fireEvent.click(screen.getByTestId('people-merge'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('dialog-confirm'));
    expect((await screen.findByRole('alert')).textContent).toBe('Those people cannot be merged.');
    await waitFor(() => expect(people.mock.calls.length).toBeGreaterThan(before));
  });

  it('a suggestion can be accepted or dismissed', async () => {
    const api = mockAdminApi();
    const merge = vi.spyOn(api, 'mergePeople');
    const distinct = vi.spyOn(api, 'markDistinct');
    await show(api);
    await waitFor(() => expect(screen.getAllByTestId('merge-suggestion')).toHaveLength(2));
    const [first, second] = screen.getAllByTestId('merge-suggestion');
    expect(first.querySelectorAll('img')).toHaveLength(2);

    fireEvent.click(within(first).getByRole('button', { name: 'Different people' }));
    await waitFor(() => expect(distinct).toHaveBeenCalledWith(1, 5, 6));
    await waitFor(() => expect(screen.getAllByTestId('merge-suggestion')).toHaveLength(1));

    fireEvent.click(within(second).getByRole('button', { name: 'Same person' }));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('dialog-confirm'));
    await waitFor(() => expect(merge).toHaveBeenCalledWith(1, 8, [9]));
    await waitFor(() => expect(screen.queryAllByTestId('merge-suggestion')).toHaveLength(0));
    await waitFor(() => expect(cards()).toHaveLength(8));
  });

  it('Regroup is disabled while grouping and the list refreshes when it ends', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = mockAdminApi();
    const people = vi.spyOn(api, 'people');
    await show(api);
    await waitFor(() => expect(cards()).toHaveLength(9));
    const regroup = screen.getByTestId('people-regroup') as HTMLButtonElement;
    expect(regroup.textContent).toBe('Regroup');
    fireEvent.click(regroup);
    await waitFor(() => expect(regroup.textContent).toBe('Grouping…'));
    expect(regroup.disabled).toBe(true);

    // What the regroup found: a new name, seen once the list is read again.
    await api.patchPerson(1, 5, { name: 'Zoya' });
    const before = people.mock.calls.length;
    for (let i = 0; i < 4 && regroup.disabled; i++) {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
    }
    await waitFor(() => expect(regroup.textContent).toBe('Regroup'));
    expect(regroup.disabled).toBe(false);
    expect(people.mock.calls.length).toBeGreaterThan(before);
    expect(card(5).textContent).toContain('Zoya');

    // No more polling once it has ended.
    const after = people.mock.calls.length;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    expect(people.mock.calls.length).toBe(after);
  });

  it('says when people grouping is off', async () => {
    const api = mockAdminApi({
      regroupPeople: async () => {
        throw new ApiError(409, 'people_off', 'People grouping is off.');
      },
    });
    await show(api);
    await waitFor(() => expect(cards()).toHaveLength(9));
    fireEvent.click(screen.getByTestId('people-regroup'));
    expect((await screen.findByRole('alert')).textContent).toBe('People grouping is turned off in Event settings.');
  });

  it('says how many faces are ungrouped', async () => {
    await show();
    await waitFor(() => expect(screen.getByTestId('people-ungrouped').textContent).toBe('37 faces are not in any group'));
  });

  it('points to Analyse photos when the faces were never analysed', async () => {
    // Indexed by an earlier release: faces, no people, and the backfill never ran.
    const api = mockAdminApi({
      people: async () => ({ people: [], suggestions: [], families: [], ungrouped_faces: 40, regrouping: false }),
    });
    const event = { ...(await api.event(1)), face_count: 40, unanalysed_count: 12 };
    render(
      <ApiContext.Provider value={api}>
        <PeoplePanel event={event} />
      </ApiContext.Provider>,
    );
    expect((await screen.findByTestId('people-empty')).textContent).toBe(
      'Run Analyse photos on the Indexing tab to group people.',
    );
    cleanup();

    // Everything analysed but no faces at all: the plain empty state.
    render(
      <ApiContext.Provider value={api}>
        <PeoplePanel event={{ ...event, face_count: 0, unanalysed_count: 0 }} />
      </ApiContext.Provider>,
    );
    expect((await screen.findByTestId('people-empty')).textContent).toBe(
      'No people yet. People appear here once the photos are indexed and grouped.',
    );
    cleanup();

    // People already, with some photos still to analyse: the hint stays, as a note.
    await show(mockAdminApi({ event: async (id) => ({ ...(await mockAdminApi().event(id)), unanalysed_count: 3 }) }));
    await waitFor(() => expect(cards()).toHaveLength(9));
    expect(screen.getByTestId('people-analyse').textContent).toBe('Run Analyse photos on the Indexing tab to group people.');
  });

  it('opens a person page from a card and comes back', async () => {
    await show();
    await waitFor(() => expect(cards()).toHaveLength(9));
    fireEvent.click(card(3));
    expect(((await screen.findByTestId('person-name')) as HTMLInputElement).value).toBe('Priya');
    fireEvent.click(screen.getByTestId('person-back'));
    await waitFor(() => expect(cards()).toHaveLength(9));
  });
});
