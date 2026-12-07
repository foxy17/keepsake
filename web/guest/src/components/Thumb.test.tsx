import { act, cleanup, fireEvent, render } from '@testing-library/preact';
import type { ThumbStore } from '../lib/thumbStore';
import { Thumb } from './Thumb';

interface Want {
  id: number;
  cb: (url: string) => void;
  onGiveUp?: () => void;
  cancel: ReturnType<typeof vi.fn>;
}

/** A store that records each `want` and lets the test deliver, give up or check the cancel. */
function fakeStore(peek: string | null = null) {
  const wants: Want[] = [];
  const store: ThumbStore = {
    peek: vi.fn(() => peek),
    want: vi.fn((id: number, cb: (url: string) => void, onGiveUp?: () => void) => {
      const cancel = vi.fn();
      wants.push({ id, cb, onGiveUp, cancel });
      return cancel;
    }),
    evict: vi.fn(),
    clear: vi.fn(),
    dispose: vi.fn(),
  };
  return { store, wants };
}

let observers: FakeIO[] = [];
class FakeIO {
  constructor(public cb: IntersectionObserverCallback) {
    observers.push(this);
  }
  observe() {}
  unobserve() {}
  disconnect() {}
  /** Reports the tile coming near the screen (`true`) or leaving it. */
  fire(near: boolean) {
    act(() => {
      this.cb([{ isIntersecting: near } as IntersectionObserverEntry], this as unknown as IntersectionObserver);
    });
  }
}

const img = (c: HTMLElement) => c.querySelector('img')!;

beforeEach(() => {
  observers = [];
  vi.stubGlobal('IntersectionObserver', FakeIO);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('Thumb', () => {
  it('asks once near the screen and cancels when it leaves before delivery', () => {
    const { store, wants } = fakeStore();
    render(<Thumb id={7} store={store} alt="" />);
    expect(store.want).not.toHaveBeenCalled();

    observers[0].fire(true);
    expect(wants.map((w) => w.id)).toEqual([7]);
    observers[0].fire(true);
    expect(wants).toHaveLength(1);

    observers[0].fire(false);
    expect(wants[0].cancel).toHaveBeenCalledTimes(1);

    // Back near the screen: asked again.
    observers[0].fire(true);
    expect(wants).toHaveLength(2);
  });

  it('cancels when the screen is left (unmounted) before delivery', () => {
    const { store, wants } = fakeStore();
    const { unmount } = render(<Thumb id={7} store={store} alt="" />);
    observers[0].fire(true);
    act(() => unmount());
    expect(wants[0].cancel).toHaveBeenCalledTimes(1);
  });

  it('does not cancel once the thumbnail has arrived', () => {
    const { store, wants } = fakeStore();
    const { container, unmount } = render(<Thumb id={7} store={store} alt="" />);
    observers[0].fire(true);
    act(() => wants[0].cb('blob:1'));
    expect(img(container).getAttribute('src')).toBe('blob:1');
    act(() => unmount());
    expect(wants[0].cancel).not.toHaveBeenCalled();
  });

  it('shows a thumbnail already in memory without asking', () => {
    const { store } = fakeStore('blob:mem');
    const { container } = render(<Thumb id={7} store={store} alt="" eager />);
    expect(img(container).getAttribute('src')).toBe('blob:mem');
    expect(store.want).not.toHaveBeenCalled();
  });

  it('evicts and asks again once when the image fails, then stays empty', () => {
    const { store, wants } = fakeStore();
    const { container } = render(<Thumb id={7} store={store} alt="" eager />);
    act(() => wants[0].cb('blob:1'));
    expect(img(container).getAttribute('src')).toBe('blob:1');

    fireEvent.error(img(container));
    expect(store.evict).toHaveBeenCalledWith([7]);
    expect(img(container).getAttribute('src') ?? '').toBe('');
    expect(wants).toHaveLength(2);

    act(() => wants[1].cb('blob:2'));
    expect(img(container).getAttribute('src')).toBe('blob:2');

    fireEvent.error(img(container));
    expect(img(container).getAttribute('src') ?? '').toBe('');
    expect(store.evict).toHaveBeenCalledTimes(1);
    expect(wants).toHaveLength(2);
  });

  it('stays empty when the store gives up, without asking again', () => {
    const { store, wants } = fakeStore();
    const onLoad = vi.fn();
    const { container, rerender } = render(<Thumb id={7} store={store} alt="" eager onLoad={onLoad} />);
    act(() => wants[0].onGiveUp?.());
    expect(img(container).getAttribute('src') ?? '').toBe('');
    // Not even when it scrolls back near the screen.
    rerender(<Thumb id={7} store={store} alt="" onLoad={onLoad} />);
    for (const io of observers) io.fire(true);
    expect(wants).toHaveLength(1);
    expect(wants[0].cancel).not.toHaveBeenCalled();

    // A different photo starts over.
    rerender(<Thumb id={8} store={store} alt="" eager onLoad={onLoad} />);
    expect(wants.map((w) => w.id)).toEqual([7, 8]);
  });
});
