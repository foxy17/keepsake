import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { Dialog } from './Dialog';
import { Icon } from './Icon';
import './PhotoDialog.css';

export interface GallerySource {
  name: string;
  count?: number;
  start?: number;
  source: (index: number, thumbnail: boolean) => string;
}

export function PhotoDialog({ start = 0, count = 0, name, close, source }: GallerySource & { close: () => void }) {
  const touch = useRef<Touch | null>(null);
  const stage = useRef<HTMLDivElement>(null);
  const [index, setIndex] = useState(start);
  const [zoom, setZoom] = useState(false);
  const [status, setStatus] = useState<'loading' | 'ready' | 'error'>('loading');
  const [small, setSmall] = useState(false);
  useLayoutEffect(() => {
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
          <button type="button" aria-label="Previous photo" disabled={!index} onClick={() => move(index - 1)}><Icon name="back" /></button>
          <span aria-live="polite">{index + 1} / {count}</span>
          <button type="button" aria-label="Next photo" disabled={index + 1 === count} onClick={() => move(index + 1)}><Icon name="back" /></button>
        </>}
        <button type="button" class="view-zoom" disabled={status !== 'ready'} onClick={() => setZoom(!zoom)}>{zoom ? 'Fit' : 'Zoom'}</button>
        <button type="button" data-autofocus onClick={close}>Close</button>
      </div>
      <div class="view-stage" ref={stage}
        onTouchStart={e => { touch.current = !zoom && e.touches.length === 1 ? e.touches[0] : null; }}
        onTouchEnd={e => {
          const from = touch.current;
          touch.current = null;
          if (!from || zoom || e.touches.length) return;
          const to = e.changedTouches[0];
          const dx = to.clientX - from.clientX;
          if (Math.abs(dx) > Math.max(50, Math.abs(to.clientY - from.clientY))) move(index + (dx < 0 ? 1 : -1));
        }}>
        {status !== 'ready' && <span role="status">{status === 'loading' ? 'Loading…' : 'Photo unavailable.'}</span>}
        {status !== 'error' && <img key={index} class={zoom ? 'zoomed' : ''} src={source(index, small)}
          alt={index === start ? name : 'Photo ' + (index + 1)}
          onLoad={e => {
            const img = e.currentTarget;
            img.style.setProperty('--photo-ratio', String(img.naturalWidth / img.naturalHeight));
            setStatus('ready');
          }}
          onError={() => small || !count ? setStatus('error') : setSmall(true)} />}
      </div>
      {small && status === 'ready' && <span class="view-note">Preview unavailable. Showing thumbnail.</span>}
    </div>
  </Dialog>;
}
