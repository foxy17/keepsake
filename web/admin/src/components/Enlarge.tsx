import { createContext, type ComponentChildren } from 'preact';
import { useContext, useEffect, useRef, useState } from 'preact/hooks';
import { Dialog } from '@photofinder/shared/navigation';
import { useApi } from '../api';
import './Enlarge.css';

type Props = {
  name: string;
  children?: ComponentChildren;
} & ({ src: string } | { eventId: number; id: number; page?: () => number[] });

type Gallery = { name: string; ids: number[]; start: number; source: (index: number, small: boolean) => string };
const OpenViewer = createContext<((gallery: Gallery) => void) | null>(null);

export function PhotoViewer({ children }: { children: ComponentChildren }) {
  const [gallery, setGallery] = useState<Gallery>();
  useEffect(() => {
    const close = () => setGallery(undefined);
    window.addEventListener('hashchange', close);
    return () => window.removeEventListener('hashchange', close);
  }, []);
  return <OpenViewer.Provider value={setGallery}>
    {children}
    {gallery && <Viewer {...gallery} close={() => setGallery(undefined)} />}
  </OpenViewer.Provider>;
}

export function Enlarge(props: Props) {
  const api = useApi();
  const show = useContext(OpenViewer);
  function open() {
    const ids = 'src' in props ? [] : props.page?.() ?? [props.id];
    show?.({
      name: props.name, ids, start: 'src' in props ? 0 : ids.indexOf(props.id),
      source: (i, small) => 'src' in props ? props.src : small
        ? api.eventPhotoThumbUrl(props.eventId, ids[i]) : api.photoPreviewUrl(props.eventId, ids[i]),
    });
  }

  return (
    <button type="button" class={props.children ? 'view-thumb' : 'view-expand'} aria-label={'Enlarge ' + props.name}
      aria-haspopup="dialog" onClick={(e) => { e.stopPropagation(); e.currentTarget.focus(); open(); }}>
      {props.children ?? <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
        <path d="M9 4H4v5m11-5h5v5M4 15v5h5m11-5v5h-5M4 4l6 6m10 10-6-6" />
      </svg>}
    </button>
  );
}

function Viewer({ start, ids, name, close, source }: Gallery & { close: () => void }) {
  const count = ids.length;
  const stage = useRef<HTMLDivElement>(null);
  const [index, setIndex] = useState(start);
  const [zoom, setZoom] = useState(false);
  const [status, setStatus] = useState<'loading' | 'ready' | 'error'>('loading');
  const [small, setSmall] = useState(false);
  useEffect(() => {
    const el = stage.current;
    if (el && zoom) el.scrollTo((el.scrollWidth - el.clientWidth) / 2, (el.scrollHeight - el.clientHeight) / 2);
  }, [zoom]);

  function move(next: number) {
    if (next < 0 || next >= count) return;
    setZoom(false);
    setStatus('loading');
    setSmall(false);
    setIndex(next);
  }

  useEffect(() => {
    function navigate(e: KeyboardEvent) {
      if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
        e.preventDefault();
        move(index + (e.key === 'ArrowLeft' ? -1 : 1));
      }
    }
    window.addEventListener('keydown', navigate);
    return () => window.removeEventListener('keydown', navigate);
  }, [index]);

  return <Dialog title="Photo viewer" onClose={close}>
    <div class="view-body">
      <div class="view-tools">
        {count > 1 && <>
          <button type="button" aria-label="Previous photo" disabled={!index} onClick={() => move(index - 1)}>←</button>
          <span aria-live="polite">{index + 1} / {count}</span>
          <button type="button" aria-label="Next photo" disabled={index + 1 === count} onClick={() => move(index + 1)}>→</button>
        </>}
        <button type="button" class="view-zoom" disabled={status !== 'ready'} onClick={() => setZoom(!zoom)}>{zoom ? 'Fit' : 'Zoom'}</button>
        <button type="button" data-autofocus onClick={close}>Close</button>
      </div>
      <div class="view-stage" ref={stage} key={index}>
        {status !== 'ready' && <span role="status">{status === 'loading' ? 'Loading…' : 'Photo unavailable.'}</span>}
        {status !== 'error' && <img class={zoom ? 'zoomed' : ''} src={source(index, small)}
          alt={index === start ? name : 'Photo ' + (index + 1)}
          onLoad={() => setStatus('ready')} onError={() => small || !count ? setStatus('error') : setSmall(true)} />}
      </div>
      {small && status === 'ready' && <span class="view-note">Preview unavailable. Showing thumbnail.</span>}
    </div>
  </Dialog>;
}
