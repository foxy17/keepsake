import type { EventAdmin, FamilySummary, PersonSummary } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { useState } from 'preact/hooks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, ApiError, type AdminApi } from '../api';
import { mockAdminApi } from '../mock';
import { FamilyList } from './FamilyList';

/** The list with families that are read again on every change, like the People tab does. */
function Harness(props: { api: AdminApi; event: EventAdmin; families: FamilySummary[]; people: PersonSummary[]; onChange: () => void }) {
  const [families, setFamilies] = useState(props.families);
  return (
    <FamilyList
      event={props.event}
      families={families}
      people={props.people}
      onChange={() => {
        props.onChange();
        void props.api.people(props.event.id).then((l) => setFamilies(l.families));
      }}
    />
  );
}

async function show(api: AdminApi = mockAdminApi()) {
  const event = await api.event(1);
  const list = await api.people(1);
  const onChange = vi.fn();
  render(
    <ApiContext.Provider value={api}>
      <Harness api={api} event={event} families={list.families} people={list.people} onChange={onChange} />
    </ApiContext.Provider>,
  );
  return { api, event, onChange };
}

const family = (id: number) => screen.getAllByTestId('family-card').find((c) => c.dataset.familyId === String(id))!;

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('FamilyList', () => {
  it('accept and dismiss', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchFamily');
    const { onChange } = await show(api);
    const suggested = family(1);
    expect(suggested.dataset.status).toBe('suggested');
    // Members 3, 4 and 5: Priya, Kabir and someone unnamed, each with a face.
    expect(suggested.querySelectorAll('img')).toHaveLength(3);
    expect(suggested.textContent).toContain('Priya');
    expect(suggested.textContent).toContain('Kabir');

    fireEvent.click(within(suggested).getByRole('button', { name: 'Accept' }));
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, 1, { status: 'accepted' }));
    await waitFor(() => expect(onChange).toHaveBeenCalled());
    await waitFor(() => expect(family(1).dataset.status).toBe('accepted'));
    expect(within(family(1)).queryByRole('button', { name: 'Accept' })).toBeNull();

    // The dismissed one can be brought back, and dismissed again.
    const dismissed = family(3);
    expect(dismissed.dataset.status).toBe('dismissed');
    expect((screen.getByTestId('families-dismissed') as HTMLDetailsElement).open).toBe(false);
    fireEvent.click(within(dismissed).getByRole('button', { name: 'Accept' }));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, 3, { status: 'accepted' }));
    await waitFor(() => expect(family(3).dataset.status).toBe('accepted'));

    await api.patchFamily(1, 1, { status: 'suggested' });
    cleanup();
    await show(api);
    fireEvent.click(within(family(1)).getByRole('button', { name: 'Dismiss' }));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, 1, { status: 'dismissed' }));
    await waitFor(() => expect(family(1).dataset.status).toBe('dismissed'));
  });

  it('a failing action reloads the list and still shows the error', async () => {
    // A regroup ran since the list was read: suggestion 1 is now 7, so Accept on 1 is a 404.
    const api = mockAdminApi();
    const { onChange } = await show(api);
    const fresh = await api.people(1);
    for (const f of fresh.families) if (f.id === 1) f.id = 7;
    vi.spyOn(api, 'people').mockResolvedValue(fresh);
    vi.spyOn(api, 'patchFamily').mockRejectedValueOnce(new ApiError(404, 'not_found', 'not found'));

    fireEvent.click(within(family(1)).getByRole('button', { name: 'Accept' }));
    await waitFor(() => expect(onChange).toHaveBeenCalledTimes(1));
    expect(screen.getByRole('alert').textContent).toBeTruthy();
    await waitFor(() => expect(family(7).dataset.status).toBe('suggested'));
    expect(screen.getAllByTestId('family-card').some((c) => c.dataset.familyId === '1')).toBe(false);
    expect(screen.getByRole('alert')).toBeTruthy();
  });

  it('an accepted family can be named', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchFamily');
    await show(api);
    const accepted = family(2);
    expect(accepted.dataset.status).toBe('accepted');
    const name = within(accepted).getByTestId('family-name') as HTMLInputElement;
    expect(name.value).toBe('The Kapoors');
    fireEvent.blur(name);
    expect(patch).not.toHaveBeenCalled();
    fireEvent.focus(name);
    fireEvent.input(name, { target: { value: 'Kapoor family ' } });
    fireEvent.blur(name);
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, 2, { name: 'Kapoor family' }));
    // An accepted family can be shared.
    expect(within(accepted).getByTestId('link-create')).toBeTruthy();
    // A suggested family has no name field yet.
    expect(within(family(1)).queryByTestId('family-name')).toBeNull();
  });

  it('every family link reads the tunnel and the links once', async () => {
    const api = mockAdminApi();
    await api.patchFamily(1, 1, { status: 'accepted' });
    await api.patchFamily(1, 3, { status: 'accepted' });
    const tunnel = vi.spyOn(api, 'tunnel');
    const links = vi.spyOn(api, 'links');
    await show(api);
    await waitFor(() => expect(screen.getAllByTestId('link-create')).toHaveLength(3));
    await waitFor(() => expect(screen.getAllByTestId('link-create').every((b) => !(b as HTMLButtonElement).disabled)).toBe(true));
    expect(tunnel).toHaveBeenCalledTimes(1);
    expect(links).toHaveBeenCalledTimes(1);
  });
});
