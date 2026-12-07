import { ApiError } from '../api';
import { ALBUM_CLOSED, closedErrorMessage, closedText, DOWNLOADS_CLOSED } from './closed';

describe('closedText', () => {
  it('gives the date the album closed, in the given locale', () => {
    const text = closedText(1805000000, 'en-GB');
    expect(text.startsWith('This album closed on ')).toBe(true);
    expect(text).toContain('2027');
    expect(text.endsWith('.')).toBe(true);
  });

  it('says the album has closed when there is no date', () => {
    expect(closedText(null)).toBe('This album has closed.');
    expect(closedText(undefined)).toBe('This album has closed.');
    expect(ALBUM_CLOSED).toBe('This album has closed.');
  });
});

describe('closedErrorMessage', () => {
  it('maps the expiry codes to guest text', () => {
    expect(closedErrorMessage(new ApiError(410, 'event_expired', 'x'))).toBe('This album has closed.');
    expect(closedErrorMessage(new ApiError(403, 'downloads_closed', 'x'))).toBe(DOWNLOADS_CLOSED);
    expect(DOWNLOADS_CLOSED).toBe('Downloads for this album have closed.');
  });

  it('leaves every other error alone', () => {
    expect(closedErrorMessage(new ApiError(403, 'event_closed', 'x'))).toBeNull();
    expect(closedErrorMessage(new Error('boom'))).toBeNull();
  });
});
