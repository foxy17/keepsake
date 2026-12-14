import { describe, expect, it } from 'vitest';
import { movedDashboard } from './Settings';

describe('live dashboard port changes', () => {
  it.each(['192.168.1.25', 'keepsake.local', '[fd00::25]', 'localhost'])('follows a direct connection to %s', (host) => {
    const current = 'http://' + host + ':8470/admin/?view=host#/settings';
    expect(movedDashboard(current, 8470, 8500, 'blush')?.href)
      .toBe('http://' + host + ':8500/admin/?view=host&dashboardTheme=blush#/settings');
  });

  it.each(['https://photos.example.org/admin/', 'https://photos.example.org:8470/admin/', 'http://localhost:5173/admin/'])(
    'leaves a proxy address unchanged at %s',
    (href) => expect(movedDashboard(href, 8470, 8500, 'ledger')).toBeNull(),
  );

  it('does not reload when the saved port has not moved', () => {
    expect(movedDashboard('http://192.168.1.25:8470/admin/', 8470, 8470, 'ledger')).toBeNull();
  });
});
