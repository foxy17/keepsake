import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { afterEach, describe, expect, it } from 'vitest';
import { type AdminApi, ApiContext } from '../api';
import { mockAdminApi } from '../mock';
import { EventDetail } from './EventDetail';

function detail(api: AdminApi, phone = false) {
  return render(
    <ApiContext.Provider value={api}>
      <EventDetail id={1} phone={phone} onTitle={() => {}} />
    </ApiContext.Provider>,
  );
}

const tabIds = () => screen.getAllByRole('tab').map((t) => t.dataset.testid);

afterEach(cleanup);

describe('EventDetail People tab', () => {
  it('sits after Photos and Uploads while People is on', async () => {
    detail(mockAdminApi());
    await screen.findByTestId('tab-people');
    expect(tabIds()).toEqual(['tab-indexing', 'tab-photos', 'tab-uploads', 'tab-people', 'tab-sharing', 'tab-settings', 'tab-guests']);
    fireEvent.click(screen.getByTestId('tab-people'));
    expect(screen.getByTestId('tab-people').getAttribute('aria-selected')).toBe('true');
  });

  it('is absent while People is off', async () => {
    const ev = await mockAdminApi().event(1);
    detail(mockAdminApi({ event: async () => ({ ...ev, features: { ...ev.features, people_enabled: false } }) }));
    await screen.findByTestId('tab-indexing');
    expect(screen.queryByTestId('tab-people')).toBeNull();
    expect(tabIds()).toHaveLength(6);
  });

  it('has its own scrolling dock on a phone, with seven sections', async () => {
    detail(mockAdminApi(), true);
    await screen.findByTestId('tab-people');
    const dock = screen.getByRole('tablist', { name: 'Event sections' });
    expect(dock.classList.contains('dock')).toBe(true);
    expect(dock.classList.contains('event-dock')).toBe(true);
    expect(screen.getAllByRole('tab')).toHaveLength(7);
    expect(screen.getByTestId('tab-people').querySelector('svg')).not.toBeNull();
    fireEvent.click(screen.getByTestId('tab-guests'));
    await waitFor(() => expect(screen.getByTestId('tab-guests').getAttribute('aria-selected')).toBe('true'));
  });
});
