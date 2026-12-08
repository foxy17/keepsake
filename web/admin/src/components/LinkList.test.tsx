import type { EventAdmin, LinkKind } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, type AdminApi } from '../api';
import { mockAdminApi } from '../mock';
import { LinkList } from './LinkList';

const TUNNEL = 'https://quiet-river.trycloudflare.com/';
const running = () => mockAdminApi({ tunnel: async () => ({ state: 'running', url: TUNNEL, url_changed: false, error: null }) });

async function show(api: AdminApi, kind: LinkKind, targetId: number, edit?: (e: EventAdmin) => EventAdmin) {
  let event = await api.event(1);
  if (edit) event = edit(event);
  render(
    <ApiContext.Provider value={api}>
      <LinkList event={event} kind={kind} targetId={targetId} />
    </ApiContext.Provider>,
  );
  return { api, event };
}

const rows = () => screen.getAllByTestId('link-row');

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('LinkList', () => {
  it('creates and shows the full address', async () => {
    const api = running();
    const create = vi.spyOn(api, 'createLink');
    await show(api, 'person', 4);
    await screen.findByTestId('link-create');
    expect(screen.queryAllByTestId('link-row')).toHaveLength(0);
    fireEvent.click(screen.getByTestId('link-create'));
    await waitFor(() => expect(create).toHaveBeenCalledWith(1, { kind: 'person', target_id: 4 }));
    await waitFor(() => expect(rows()).toHaveLength(1));
    const path = (await create.mock.results[0].value).path as string;
    await waitFor(() =>
      expect(within(rows()[0]).getByTestId('link-address').textContent).toBe(`https://quiet-river.trycloudflare.com${path}`),
    );
    expect(path).toMatch(/^\/e\/asha-rohan\/\?k=/);
    expect(within(rows()[0]).getByTestId('link-visits').textContent).toBe('0 visits');
    expect((within(rows()[0]).getByTestId('link-copy') as HTMLButtonElement).disabled).toBe(false);
  });

  it('shows only the path while the public link is off', async () => {
    const api = mockAdminApi();
    const links = await api.links(1);
    await show(api, 'person', 3);
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(within(rows()[0]).getByTestId('link-address').textContent).toBe(links[0].path);
    expect(within(rows()[0]).getByTestId('link-visits').textContent).toBe('2 visits');
    expect(screen.getByTestId('links-tunnel-off').textContent).toContain('Start the public link');
  });

  it('lists only the links of its own person or family', async () => {
    const api = mockAdminApi();
    await api.createLink(1, { kind: 'family', target_id: 2 });
    await show(api, 'family', 2);
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(within(rows()[0]).getByTestId('link-address').textContent).toContain('/e/asha-rohan/?k=');
  });

  it('revoke asks first', async () => {
    const api = running();
    const revoke = vi.spyOn(api, 'revokeLink');
    await show(api, 'person', 3);
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(within(rows()[0]).getByTestId('link-revoke'));
    const dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('Guests with this link will no longer see these photos.');
    fireEvent.click(within(dialog).getByTestId('dialog-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(revoke).not.toHaveBeenCalled();

    fireEvent.click(within(rows()[0]).getByTestId('link-revoke'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('dialog-confirm'));
    await waitFor(() => expect(revoke).toHaveBeenCalledWith(1, 1));
    await waitFor(() => expect(rows()[0].textContent).toContain('No longer works'));
    expect(within(rows()[0]).queryByTestId('link-revoke')).toBeNull();
    expect(within(rows()[0]).queryByTestId('link-copy')).toBeNull();
  });

  it('says when links are turned off', async () => {
    const api = mockAdminApi();
    await show(api, 'person', 3, (e) => ({ ...e, features: { ...e.features, person_links: false } }));
    expect((await screen.findByTestId('links-off')).textContent).toBe('Person links are turned off in Event settings.');
    expect(screen.queryByTestId('link-create')).toBeNull();
    expect(screen.queryAllByTestId('link-row')).toHaveLength(0);
  });
});
