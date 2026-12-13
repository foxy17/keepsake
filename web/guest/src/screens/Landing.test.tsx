import type { EventPublic } from '@photofinder/shared';
import { fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { ApiError } from '../api';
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

it('accepts a name without a password after the host clears it', async () => {
  const enter = vi.fn();
  render(<Landing api={mockGuestApi({ enter })} event={{ ...event, passwordless: true }} initialName="Mia" onEntered={vi.fn()} />);
  expect(screen.queryByTestId('enter-password')).toBeNull();
  fireEvent.click(screen.getByTestId('enter-submit'));
  await waitFor(() => expect(enter).toHaveBeenCalledWith({ name: 'Mia', contact: null, password: '' }));
});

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

describe('Landing when the link has expired', () => {
  async function enterWith(onExpired?: () => void) {
    const enter = vi.fn(async () => {
      throw new ApiError(410, 'event_expired', 'This album has closed.');
    });
    render(<Landing api={mockGuestApi({ enter })} event={event} initialName="Mia" onEntered={vi.fn()} onExpired={onExpired} />);
    fireEvent.input(screen.getByTestId('enter-password'), { target: { value: 'rose' } });
    fireEvent.click(screen.getByTestId('enter-submit'));
    await waitFor(() => expect(enter).toHaveBeenCalled());
  }

  it('hands an event_expired answer to the page', async () => {
    const onExpired = vi.fn();
    await enterWith(onExpired);
    await waitFor(() => expect(onExpired).toHaveBeenCalledTimes(1));
    expect(screen.queryByTestId('enter-error')).toBeNull();
  });

  it('says the album has closed when nobody takes it', async () => {
    await enterWith();
    expect((await screen.findByTestId('enter-error')).textContent).toBe('This album has closed.');
  });
});

describe('Landing with a person link', () => {
  it('the password form is the same with a link', async () => {
    const plain = render(<Landing api={mockGuestApi()} event={event} initialName="" onEntered={vi.fn()} />);
    const without = plain.container.innerHTML;
    plain.unmount();

    const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: false, link_label: 'Photos picked for you' }));
    const onEntered = vi.fn();
    const { container } = render(
      <Landing api={mockGuestApi({ enter })} event={event} initialName="" link="tok-1" onEntered={onEntered} />,
    );
    // Same fields, same words: the link asks for the event password like anyone else.
    expect(container.innerHTML).toBe(without);
    expect(screen.getByLabelText('Event password')).toBeTruthy();

    fireEvent.input(screen.getByTestId('enter-name'), { target: { value: 'Mia' } });
    fireEvent.input(screen.getByTestId('enter-password'), { target: { value: 'rose' } });
    fireEvent.click(screen.getByTestId('enter-submit'));
    await waitFor(() => expect(enter).toHaveBeenCalledWith({ name: 'Mia', contact: null, password: 'rose', link: 'tok-1' }));
    await waitFor(() => expect(onEntered).toHaveBeenCalledWith(expect.objectContaining({ link_label: 'Photos picked for you' })));
  });

  it('hands a dead link to the page', async () => {
    const enter = vi.fn(async () => {
      throw new ApiError(410, 'link_gone', 'This link is no longer active. Ask the hosts for a new one.');
    });
    const onLinkGone = vi.fn();
    render(<Landing api={mockGuestApi({ enter })} event={event} initialName="Mia" link="tok-1" onEntered={vi.fn()} onLinkGone={onLinkGone} />);
    fireEvent.input(screen.getByTestId('enter-password'), { target: { value: 'rose' } });
    fireEvent.click(screen.getByTestId('enter-submit'));
    await waitFor(() => expect(onLinkGone).toHaveBeenCalledTimes(1));
    expect(screen.queryByTestId('enter-error')).toBeNull();
  });
});
