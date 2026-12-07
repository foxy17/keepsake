import type { EventPublic } from '@photofinder/shared';
import { render } from '@testing-library/preact';
import { mockGuestApi } from '../mock';
import { Landing } from './Landing';

const event: EventPublic = {
  slug: 'asha-rohan',
  name: 'Asha & Rohan',
  has_cover: true,
  status: 'open',
  require_contact: false,
  theme: 'ledger',
  allow_all_photos: true,
  download_mode: 'originals',
  session: null,
};

afterEach(() => {
  vi.unstubAllGlobals();
});

function coverSrc(): string | null {
  const api = mockGuestApi({ coverUrl: (size) => (size === 'phone' ? 'data:,phone' : 'data:,full') });
  const { container } = render(<Landing api={api} event={event} initialName="" onEntered={vi.fn()} />);
  return container.querySelector('[data-testid="cover"] img')!.getAttribute('src');
}

/** A `matchMedia` whose every query has the given result. */
function stubMatchMedia(matches: boolean) {
  const matchMedia = vi.fn((query: string) => ({ matches, media: query }) as MediaQueryList);
  vi.stubGlobal('matchMedia', matchMedia);
  return matchMedia;
}

describe('Landing cover', () => {
  it('asks for the phone cover on a narrow screen', () => {
    const matchMedia = stubMatchMedia(true);
    expect(coverSrc()).toBe('data:,phone');
    expect(matchMedia).toHaveBeenCalledWith('(max-width: 700px)');
  });

  it('asks for the full cover on a wide screen and without matchMedia', () => {
    stubMatchMedia(false);
    expect(coverSrc()).toBe('data:,full');
    vi.stubGlobal('matchMedia', undefined);
    expect(coverSrc()).toBe('data:,full');
  });
});
