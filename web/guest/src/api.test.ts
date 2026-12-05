import { ApiError, errorMessage, isTransient } from './api';

describe('errorMessage', () => {
  it('has specific text for the codes guests can hit mid-session', () => {
    expect(errorMessage(new ApiError(403, 'downloads_disabled', ''))).toBe('Downloads have been turned off for this event.');
    expect(errorMessage(new ApiError(404, 'file_missing', ''))).toBe("This photo isn't available to download right now.");
    expect(errorMessage(new ApiError(403, 'all_photos_disabled', ''))).toBe(
      'All photos is no longer available. Showing your photos.',
    );
    expect(errorMessage(new ApiError(422, 'invalid', 'That name is too long.'))).toBe('That name is too long.');
  });
});

describe('isTransient', () => {
  it('treats dropped connections and proxy error pages as transient', () => {
    expect(isTransient(new ApiError(0, 'network', ''))).toBe(true);
    expect(isTransient(new ApiError(502, 'http_502', ''))).toBe(true);
    expect(isTransient(new ApiError(503, 'queue_full', ''))).toBe(false);
    expect(isTransient(new ApiError(404, 'not_found', ''))).toBe(false);
    expect(isTransient(new Error('x'))).toBe(false);
  });
});

