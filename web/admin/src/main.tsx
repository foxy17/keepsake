import { APP_NAME } from '@photofinder/shared';
import { render } from 'preact';
import { type AdminApi, httpAdminApi } from './api';
import { App } from './app';
import { DriveCallback, readDriveCallback } from './components/DriveLogin';
import { dashboardTheme, DASHBOARD_THEME_KEY, THEME_NAMES } from './lib/theme';
import './styles.css';

// The browser gives the new dashboard port its own local storage.
const driveCallback = readDriveCallback();
const address = new URL(location.href);
const theme = address.searchParams.get('dashboardTheme');
if (theme && Object.hasOwn(THEME_NAMES, theme)) {
  document.documentElement.dataset.theme = theme;
  try {
    localStorage.setItem(DASHBOARD_THEME_KEY, theme);
  } catch {
    // Private browsing can disable storage.
  }
  address.searchParams.delete('dashboardTheme');
  history.replaceState(null, '', address);
}
document.documentElement.dataset.theme = dashboardTheme();
document.title = `${APP_NAME} dashboard`;
const root = document.getElementById('app')!;
const start = (api: AdminApi) => render(driveCallback ? <DriveCallback api={api} {...driveCallback} /> : <App api={api} />, root);

if (import.meta.env.VITE_MOCK) {
  // `npm run dev:mock`: no server needed. Kept out of the production bundle by the static check above.
  void import('./mock').then(({ mockAdminApi, simulatedModels }) => start(mockAdminApi({ models: simulatedModels() })));
} else {
  start(httpAdminApi());
}
