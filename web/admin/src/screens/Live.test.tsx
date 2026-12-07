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

describe('Live now: free link load', () => {
  it('shows the free link load while the link runs', async () => {
    showLive({ in_flight: 37, peak: 112, soft_limit: 150, cap: 200 });
    const value = await screen.findByTestId('tunnel-load');
    expect(value.textContent).toBe('37 of 200 requests');
    const card = value.closest('.card')!;
    expect(card.textContent).toContain('Free link load');
    expect(card.textContent).toContain('Highest in the last minute: 112.');
    expect(card.textContent).not.toContain('Busy');
  });

  it('says when photos are waiting', async () => {
    showLive({ in_flight: 150, peak: 170, soft_limit: 150, cap: 200 });
    const value = await screen.findByTestId('tunnel-load');
    expect(value.textContent).toBe('150 of 200 requests');
    const card = value.closest('.card')!;
    expect(card.textContent).toContain('Busy: photos are waiting a moment before they load.');
    expect(card.textContent).not.toContain('Highest in the last minute');
  });

  it('hides the card when the free link is off', async () => {
    showLive();
    await screen.findByText('Nobody is looking at photos right now.');
    expect(screen.queryByTestId('tunnel-load')).toBeNull();
    expect(screen.queryByText('Free link load')).toBeNull();
  });
});
