// Original line drawings on a shared 24-unit grid.
const drawings = {
  eye: <><path d="M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12Z"/><circle cx="12" cy="12" r="2.8"/></>,
  events: <><rect x="5" y="5" width="14" height="16" rx="2"/><path d="M8 3h9M5 10h14m-10 4h5"/></>,
  live: <><path d="M2 12h5l3-7 4 14 3-7h5"/></>,
  log: <><path d="M5 4h14v16l-2-1.5-2.5 1.5-2.5-1.5L9.5 20 7 18.5 5 20Z M9 8h6m-6 4h6"/></>,
  settings: <><path d="M4 7h9m4 0h3M4 17h3m4 0h9"/><circle cx="15" cy="7" r="2.5"/><circle cx="9" cy="17" r="2.5"/></>,
  indexing: <><path d="M8 3H4v5m12-5h4v5M4 16v5h4m12-5v5h-4M3 12h18"/><path d="M8 8h8m-8 8h5"/></>,
  star: <path d="m12 2 3 6.5 7 .9-5.2 5 1.4 7-6.2-3.6-6.2 3.6 1.4-7-5.2-5 7-.9Z"/>,
  photos: <><rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="9" cy="9" r="1.3"/><path d="m4 17 5-4 3 2 4-5 5 6"/></>,
  sharing: <><path d="M12 15V3m-4 4 4-4 4 4M7 10H5v10h14V10h-2"/></>,
  guests: <><circle cx="9" cy="8" r="3"/><path d="M3 20v-2a6 6 0 0 1 12 0v2m0-15a3 3 0 0 1 0 6m2 3a5 5 0 0 1 4 5"/></>,
  people: <><path d="M4 8V5.5A1.5 1.5 0 0 1 5.5 4H8m8 0h2.5A1.5 1.5 0 0 1 20 5.5V8m0 8v2.5a1.5 1.5 0 0 1-1.5 1.5H16m-8 0H5.5A1.5 1.5 0 0 1 4 18.5V16"/><circle cx="12" cy="10" r="2.6"/><path d="M7.8 16.5a4.6 4.6 0 0 1 8.4 0"/></>,
  mine: <><rect x="3" y="3" width="18" height="18" rx="4"/><circle cx="12" cy="9" r="2.8"/><path d="M6.5 18a5.6 5.6 0 0 1 11 0"/></>,
  select: <><rect x="3.5" y="3.5" width="17" height="17" rx="4"/><path d="m7.5 12 3 3 6-6"/></>,
  more: <g fill="currentColor" stroke="none"><circle cx="5" cy="12" r="1.8"/><circle cx="12" cy="12" r="1.8"/><circle cx="19" cy="12" r="1.8"/></g>,
  back: <path d="m14.5 5-7 7 7 7"/>,
  close: <path d="m6 6 12 12M6 18 18 6"/>,
  logout: <path d="M10 4H4v16h6m-1-8h12m-5-5 5 5-5 5"/>,
  camera: <><path d="m8 6 1.5-2h5L16 6h4v14H4V6Z"/><circle cx="12" cy="12.5" r="3.5"/></>,
  download: <path d="M12 3v12m-4-4 4 4 4-4M4 16v4h16v-4"/>,
};

export type IconName = keyof typeof drawings;

export function Icon({ name }: { name: IconName }) {
  return <svg class="nav-icon" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">{drawings[name]}</svg>;
}
