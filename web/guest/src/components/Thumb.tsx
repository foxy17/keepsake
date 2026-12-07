import { useEffect, useRef, useState } from 'preact/hooks';
import type { ThumbStore } from '../lib/thumbStore';

/** Thumbnails are asked for this far outside the screen, as {@link RetryImg} loads them. */
const NEAR_SCREEN = '300px 0px';

interface Props {
  id: number;
  store: ThumbStore;
  alt: string;
  class?: string;
  'aria-hidden'?: 'true';
  /** Skip the near-screen check (the viewer's placeholder is always on screen). */
  eager?: boolean;
  onLoad?: (e: Event) => void;
}

interface Shown {
  store: ThumbStore;
  id: number;
  src: string | null;
  /** The `<img>` failed once and the thumbnail was asked for again. */
  retried: boolean;
  /** No thumbnail is coming: the store gave up on it, or the second try failed to load too. */
  gaveUp: boolean;
}

/** A thumbnail from the {@link ThumbStore}, asked for once it comes near the screen. */
export function Thumb({ id, store, eager, onLoad, ...rest }: Props) {
  const img = useRef<HTMLImageElement>(null);
  const fresh = (): Shown => ({ store, id, src: store.peek(id), retried: false, gaveUp: false });
  const [state, setState] = useState<Shown>(fresh);
  // A new photo or a new store starts over.
  const current = state.store === store && state.id === id ? state : fresh();
  const waiting = current.src === null && !current.gaveUp;

  useEffect(() => {
    if (!waiting) return;
    const base = current;
    let cancel: (() => void) | null = null;
    let settled = false;
    const want = () => {
      if (cancel || settled) return;
      cancel = store.want(
        id,
        (url) => {
          settled = true;
          setState({ ...base, src: url });
        },
        // The server still has no thumbnail for it: leave the tile empty instead of waiting on.
        () => {
          settled = true;
          setState({ ...base, gaveUp: true });
        },
      );
    };
    const stop = () => {
      if (!settled) cancel?.();
      cancel = null;
    };
    const el = img.current;
    let io: IntersectionObserver | null = null;
    if (eager || !el || typeof IntersectionObserver === 'undefined') {
      want();
    } else {
      io = new IntersectionObserver((entries) => (entries.some((e) => e.isIntersecting) ? want() : stop()), {
        rootMargin: NEAR_SCREEN,
      });
      io.observe(el);
    }
    return () => {
      io?.disconnect();
      stop();
    };
  }, [store, id, waiting, current.retried, eager]);

  /** A stored copy the browser cannot show: forget it and ask the server once more. */
  function failed() {
    if (current.src === null) return;
    if (current.retried) {
      setState({ ...current, src: null, gaveUp: true });
      return;
    }
    store.evict([id]);
    setState({ ...current, src: null, retried: true });
  }

  return (
    <img
      {...rest}
      ref={img}
      src={current.src ?? undefined}
      decoding="async"
      onLoad={onLoad}
      onError={failed}
    />
  );
}
