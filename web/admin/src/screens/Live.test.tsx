import type { LiveStatus, TunnelLoad } from '@photofinder/shared';
import { cleanup, render, screen } from '@testing-library/preact';
import { afterEach, describe, expect, it } from 'vitest';
import { App } from '../app';
import { mockAdminApi } from '../mock';

function showLive(tunnel_load?: TunnelLoad) {
  const status: LiveStatus = { guests: [], bandwidth_bps: 0, selfie_queue: 0, ...(tunnel_load ? { tunnel_load } : {}) };
  window.location.hash = '#/live';
  return render(<App api={mockAdminApi({ live: async () => status })} />);
}

afterEach(() => {
  cleanup();
});

describe('Live now: requests the PC is answering', () => {
  it('shows the requests being answered while the free link runs', async () => {
    showLive({ in_flight: 37, peak: 112, soft_limit: 150, cap: 200 });
    const value = await screen.findByTestId('tunnel-load');
    expect(value.textContent).toBe('37 right now');
    const card = value.closest('.card')!;
    expect(card.textContent).toContain('Requests your PC is answering');
    expect(card.textContent).toContain('Highest in the last minute: 112.');
    expect(card.textContent).not.toContain('Busy');
  });

  it('says photos are waiting once the last minute reached the limit', async () => {
    // Back under the limit now, but photos were turned away within the last minute.
    showLive({ in_flight: 12, peak: 150, soft_limit: 150, cap: 200 });
    const value = await screen.findByTestId('tunnel-load');
    expect(value.textContent).toBe('12 right now');
    const card = value.closest('.card')!;
    expect(card.textContent).toContain('Busy: photos are waiting a moment before they load.');
    expect(card.textContent).not.toContain('Highest in the last minute');
  });

  it('is not busy just below the limit', async () => {
    showLive({ in_flight: 149, peak: 149, soft_limit: 150, cap: 200 });
    const card = (await screen.findByTestId('tunnel-load')).closest('.card')!;
    expect(card.textContent).toContain('Highest in the last minute: 149.');
    expect(card.textContent).not.toContain('Busy');
  });

  it('hides the card when the free link is off', async () => {
    showLive();
    await screen.findByText('Nobody is looking at photos right now.');
    expect(screen.queryByTestId('tunnel-load')).toBeNull();
    expect(screen.queryByText('Requests your PC is answering')).toBeNull();
  });
});
