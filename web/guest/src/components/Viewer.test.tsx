import type { PhotoItem } from '@photofinder/shared';
import { fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { useState } from 'preact/hooks';
import { Viewer } from './Viewer';

/** Every `new Image()` the viewer makes, with each `src` it was given in order. */
let made: FakeImage[] = [];
class FakeImage {
  sets: string[] = [];
  constructor() {
    made.push(this);
  }
  set src(value: string) {
    this.sets.push(value);
  }
  get src(): string {
    return this.sets[this.sets.length - 1] ?? '';
  }
}

const items: PhotoItem[] = [1, 2, 3, 4].map((id) => ({ id, width: 4, height: 3, score: null }));

function Harness({ start }: { start: number }) {
  const [index, setIndex] = useState(start);
  const [open, setOpen] = useState(true);
  if (!open) return null;
  return (
    <Viewer
      items={items}
      index={index}
      total={items.length}
      hasMore={false}
      thumbUrl={(id) => `/t/${id}`}
      previewUrl={(id) => `/p/${id}`}
      downloadUrl={null}
      onIndex={setIndex}
      onClose={() => setOpen(false)}
      onNeedMore={() => {}}
    />
  );
}

/** The current photo's preview finishes loading. */
function loadPreview() {
  fireEvent.load(document.querySelector('.viewer-img')!);
}

beforeEach(() => {
  made = [];
  vi.stubGlobal('Image', FakeImage);
});
afterEach(() => {
  vi.unstubAllGlobals();
});

describe('Viewer prefetch', () => {
  it('prefetches the next preview only after the current one loads', async () => {
    render(<Harness start={0} />);
    await waitFor(() => expect(screen.getByTestId('viewer')).toBeTruthy());
    expect(made).toHaveLength(0);

    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));
    expect(made[0].sets).toEqual(['/p/2']);
  });

  it('cancels the prefetch when the guest goes back instead', async () => {
    render(<Harness start={1} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));
    expect(made[0].sets).toEqual(['/p/3']);

    fireEvent.click(screen.getByTestId('viewer-prev'));
    await waitFor(() => expect(made[0].sets).toEqual(['/p/3', '']));
    // Photo 1 has not loaded yet, so nothing new is fetched behind it.
    expect(made).toHaveLength(1);
  });

  it('keeps the prefetch when the guest moves to that photo', async () => {
    render(<Harness start={0} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));

    fireEvent.click(screen.getByTestId('viewer-next'));
    await waitFor(() => expect(screen.getByText('2 of 4')).toBeTruthy());
    expect(made).toHaveLength(1);
    expect(made[0].sets).toEqual(['/p/2']);

    loadPreview();
    await waitFor(() => expect(made).toHaveLength(2));
    expect(made[1].sets).toEqual(['/p/3']);
    expect(made[0].sets).toEqual(['/p/2']);
  });

  it('waits for a revisited preview to load again before prefetching', async () => {
    render(<Harness start={1} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));
    expect(made[0].sets).toEqual(['/p/3']);

    // On to photo 3, then straight back to 2 before 3 has loaded.
    fireEvent.click(screen.getByTestId('viewer-next'));
    await waitFor(() => expect(screen.getByText('3 of 4')).toBeTruthy());
    fireEvent.click(screen.getByTestId('viewer-prev'));
    await waitFor(() => expect(made[0].sets).toEqual(['/p/3', '']));
    // Photo 2's preview is loading again in a new element: nothing else starts beside it.
    expect(made).toHaveLength(1);

    loadPreview();
    await waitFor(() => expect(made).toHaveLength(2));
    expect(made[1].sets).toEqual(['/p/3']);
  });

  it('cancels the prefetch on close', async () => {
    render(<Harness start={0} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));

    fireEvent.click(screen.getByTestId('viewer-close'));
    await waitFor(() => expect(made[0].sets).toEqual(['/p/2', '']));
  });
});
