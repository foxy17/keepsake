import { slugFromPath } from './slug';

describe('slugFromPath', () => {
  it('reads the slug from /e/<slug>/', () => {
    expect(slugFromPath('/e/asha-rohan/')).toBe('asha-rohan');
    expect(slugFromPath('/e/x')).toBe('x');
    expect(slugFromPath('/e/asha-rohan/index.html')).toBe('asha-rohan');
  });
  it('returns null for other paths', () => {
    expect(slugFromPath('/')).toBeNull();
    expect(slugFromPath('/e/')).toBeNull();
    expect(slugFromPath('/admin/')).toBeNull();
  });
});
