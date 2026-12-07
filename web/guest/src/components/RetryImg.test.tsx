import { act, fireEvent, render, waitFor } from '@testing-library/preact';
import { LoadQueue } from '../lib/loadQueue';
import { RetryImg, retrySrc } from './RetryImg';

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  vi.spyOn(Math, 'random').mockReturnValue(0.5); // no jitter
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function advance(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

describe('retrySrc', () => {
  it('adds a retry parameter after the first try, but not to data: URLs', () => {
    expect(retrySrc('/e/x/api/photos/1/thumb', 0)).toBe('/e/x/api/photos/1/thumb');
    expect(retrySrc('/e/x/api/photos/1/thumb', 2)).toBe('/e/x/api/photos/1/thumb?retry=2');
    expect(retrySrc('/a?b=1', 1)).toBe('/a?b=1&retry=1');
    expect(retrySrc('data:image/svg+xml,x', 1)).toBe('data:image/svg+xml,x');
  });
});

describe('RetryImg', () => {
  it('retries a failed load with increasing delays, then gives up', async () => {
    const onGiveUp = vi.fn();
    const { container } = render(<RetryImg src="/t/1" alt="" onGiveUp={onGiveUp} />);
    const img = () => container.querySelector('img')!;
    expect(img().getAttribute('src')).toBe('/t/1');

    fireEvent.error(img());
    await advance(999);
    expect(img().getAttribute('src')).toBe('/t/1');
    await advance(1);
    expect(img().getAttribute('src')).toBe('/t/1?retry=1');

    fireEvent.error(img());
    await advance(3000);
    expect(img().getAttribute('src')).toBe('/t/1?retry=2');
    fireEvent.error(img());
    await advance(8000);
    expect(img().getAttribute('src')).toBe('/t/1?retry=3');
    expect(onGiveUp).not.toHaveBeenCalled();
    fireEvent.error(img());
    expect(onGiveUp).toHaveBeenCalledTimes(1);
  });

  it('loads queued images a few at a time', async () => {
    vi.stubGlobal('IntersectionObserver', undefined);
    const q = new LoadQueue(2);
    const { container } = render(
      <div>
        {[1, 2, 3, 4, 5].map((n) => (
          <RetryImg key={n} src={`/t/${n}`} queue={q} alt="" />
        ))}
      </div>,
    );
    await advance(0);
    const srcs = () => [...container.querySelectorAll('img')].map((i) => i.getAttribute('src'));
    expect(srcs()).toEqual(['/t/1', '/t/2', null, null, null]);

    fireEvent.load(container.querySelectorAll('img')[0]);
    await advance(0);
    expect(srcs()).toEqual(['/t/1', '/t/2', '/t/3', null, null]);

    // A failure frees the slot at once; the retry queues again after its delay.
    fireEvent.error(container.querySelectorAll('img')[1]);
    await advance(0);
    expect(srcs()[3]).toBe('/t/4');
    expect(q.running).toBe(2);
  });

  it('frees its slot when unmounted mid-load', async () => {
    vi.useRealTimers();
    const tick = () => act(() => new Promise<void>((r) => setTimeout(r, 20)));
    vi.stubGlobal('IntersectionObserver', undefined);
    const q = new LoadQueue(1);
    const first = render(<RetryImg src="/t/1" queue={q} alt="" />);
    await tick();
    expect(q.running).toBe(1);
    first.unmount();
    // Preact runs effect cleanups of unmounted components after the next paint.
    await waitFor(() => expect(q.running).toBe(0));
  });

  it('drops a load in progress when unmounted', async () => {
    vi.useRealTimers();
    const view = render(<RetryImg src="/p/1" alt="" />);
    const el = view.container.querySelector('img')!;
    expect(el.getAttribute('src')).toBe('/p/1');

    // A new src replaces the old one in place; nothing removes it.
    view.rerender(<RetryImg src="/p/2" alt="" />);
    await act(() => new Promise<void>((r) => setTimeout(r, 20)));
    expect(view.container.querySelector('img')).toBe(el);
    expect(el.getAttribute('src')).toBe('/p/2');

    view.unmount();
    // Preact runs effect cleanups of unmounted components after the next paint.
    await waitFor(() => expect(el.hasAttribute('src')).toBe(false));
  });
});
