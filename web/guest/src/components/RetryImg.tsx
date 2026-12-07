import { useEffect, useRef, useState } from 'preact/hooks';
import type { LoadQueue } from '../lib/loadQueue';

/**
 * Waits before each retry of an image that failed to load. A busy tunnel answers 429 and a
 * thumbnail written a moment after its photo row was listed answers 404; both clear up.
 */
export const IMG_RETRY_DELAYS_MS = [1000, 3000, 8000];

/** Queued images start loading this far outside the screen. */
const NEAR_SCREEN = '300px 0px';

/** `src` for attempt `n`: a fresh URL, so no cache can replay the failure. */
export function retrySrc(src: string, attempt: number): string {
  if (attempt === 0 || /^(data|blob):/.test(src)) return src;
  return `${src}${src.includes('?') ? '&' : '?'}retry=${attempt}`;
}

/** Spread retries out so a page of failed tiles does not come back all at once. */
function jitter(ms: number): number {
  return Math.round(ms * (0.75 + Math.random() * 0.5));
}

interface Props {
  src: string;
  alt: string;
  class?: string;
  decoding?: 'async' | 'auto' | 'sync';
  'aria-hidden'?: 'true';
  /** Load through this queue, and only once the image is near the screen. */
  queue?: LoadQueue;
  onLoad?: (e: Event) => void;
  /** Every retry failed. */
  onGiveUp?: () => void;
}

interface Attempt {
  src: string;
  attempt: number;
  /** False while a queued image waits for the screen or a free slot. */
  ready: boolean;
}

/** An `<img>` that retries a failed load a few times, optionally through a {@link LoadQueue}. */
export function RetryImg({ src, queue, onLoad, onGiveUp, ...rest }: Props) {
  const img = useRef<HTMLImageElement>(null);
  const fresh = (attempt: number): Attempt => ({ src, attempt, ready: !queue });
  const [state, setState] = useState<Attempt>(() => fresh(0));
  // A new src starts over.
  const current = state.src === src ? state : fresh(0);
  // The queue slot this image is loading in, if any.
  const slot = useRef<(() => void) | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const free = () => {
    slot.current?.();
    slot.current = null;
  };

  useEffect(
    () => () => {
      clearTimeout(timer.current);
      free();
    },
    [src],
  );

  // On unmount only: without a src the browser drops a load still in progress, so a preview the
  // guest swiped past stops using a slot on the tunnel. (On a src change the new one is in place.)
  useEffect(() => {
    const el = img.current;
    return () => el?.removeAttribute('src');
  }, []);

  // A queued image waits until it is near the screen, then for a free slot.
  useEffect(() => {
    if (!queue || current.ready) return;
    const { attempt } = current;
    let granted = false;
    let waiting: (() => void) | null = null;
    const take = () => {
      if (granted || waiting) return;
      let release: (() => void) | null = null;
      const start = () => {
        granted = true;
        if (release) slot.current = release;
        setState({ src, attempt, ready: true });
      };
      release = queue.request(start);
      if (granted) slot.current = release;
      else waiting = release;
    };
    const cancel = () => {
      waiting?.();
      waiting = null;
    };
    const el = img.current;
    let io: IntersectionObserver | null = null;
    if (el && typeof IntersectionObserver !== 'undefined') {
      io = new IntersectionObserver((entries) => (entries.some((e) => e.isIntersecting) ? take() : cancel()), {
        rootMargin: NEAR_SCREEN,
      });
      io.observe(el);
    } else {
      take();
    }
    return () => {
      io?.disconnect();
      if (!granted) cancel();
    };
  }, [queue, src, current.ready, current.attempt]);

  function loaded(e: Event) {
    free();
    onLoad?.(e);
  }

  function failed() {
    free();
    const delay = IMG_RETRY_DELAYS_MS[current.attempt];
    if (delay === undefined) {
      onGiveUp?.();
      return;
    }
    const next = fresh(current.attempt + 1);
    timer.current = setTimeout(() => setState(next), jitter(delay));
  }

  return (
    <img
      {...rest}
      ref={img}
      src={current.ready ? retrySrc(src, current.attempt) : undefined}
      onLoad={loaded}
      onError={failed}
    />
  );
}
