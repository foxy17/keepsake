import { render } from 'preact';
import { type AdminApi, httpAdminApi } from './api';
import { App } from './app';
import './styles.css';

const root = document.getElementById('app')!;
const start = (api: AdminApi) => render(<App api={api} />, root);

if (import.meta.env.VITE_MOCK) {
  // `npm run dev:mock`: no server needed. Kept out of the production bundle by the static check above.
  void import('./mock').then(({ mockAdminApi, simulatedModels }) => start(mockAdminApi({ models: simulatedModels() })));
} else {
  start(httpAdminApi());
}
