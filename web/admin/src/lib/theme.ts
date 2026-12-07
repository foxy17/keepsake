import type { Theme } from '@photofinder/shared';

export const THEME_NAMES = {
  ledger: 'Ledger',
  nocturne: 'Nocturne',
  limon: 'Limon',
  blush: 'Blush',
} satisfies Record<Theme, string>;

export const DASHBOARD_THEME_KEY = 'keepsake.dashboard.theme';

export function dashboardTheme(): Theme {
  const applied = document.documentElement.dataset.theme;
  if (applied && Object.hasOwn(THEME_NAMES, applied)) return applied as Theme;
  try {
    const value = localStorage.getItem(DASHBOARD_THEME_KEY);
    if (value && Object.hasOwn(THEME_NAMES, value)) return value as Theme;
  } catch {
    // Browser storage can be unavailable in a private or restricted window.
  }
  return 'ledger';
}
