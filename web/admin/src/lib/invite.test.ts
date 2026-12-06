import { describe, expect, it } from 'vitest';
import { guestLink, inviteMessage } from './invite';

describe('guestLink', () => {
  it('builds the event link from the tunnel URL and slug', () => {
    expect(guestLink('https://a-b.trycloudflare.com', 'asha-rohan')).toBe('https://a-b.trycloudflare.com/e/asha-rohan/');
  });

  it('puts an encoded password in the fragment', () => {
    expect(guestLink('https://a-b.trycloudflare.com', 'asha-rohan', 'rose garden')).toBe(
      'https://a-b.trycloudflare.com/e/asha-rohan/#pw=rose%20garden',
    );
  });

  it('tolerates a trailing slash and ignores an empty password', () => {
    expect(guestLink('https://a-b.trycloudflare.com/', 'asha-rohan', '')).toBe('https://a-b.trycloudflare.com/e/asha-rohan/');
  });
});

describe('inviteMessage', () => {
  it('without a password', () => {
    expect(inviteMessage('Asha & Rohan', 'https://x/e/a/')).toBe(
      "The photos from Asha & Rohan are ready. Open https://x/e/a/ to see them. A quick selfie picks out the ones you're in.",
    );
  });

  it('with a password', () => {
    expect(inviteMessage('Asha & Rohan', 'https://x/e/a/', 'rose')).toBe(
      "The photos from Asha & Rohan are ready. Open https://x/e/a/ and enter the password rose to see them. A quick selfie picks out the ones you're in.",
    );
  });
});
