import { passwordFromHash } from './password';

describe('passwordFromHash', () => {
  it('decodes #pw=', () => {
    expect(passwordFromHash('#pw=rose%20garden')).toBe('rose garden');
    expect(passwordFromHash('#a=1&pw=x%26y')).toBe('x&y');
  });
  it('returns null when absent or empty', () => {
    expect(passwordFromHash('')).toBeNull();
    expect(passwordFromHash('#pw=')).toBeNull();
    expect(passwordFromHash('#other=1')).toBeNull();
  });
  it('survives a malformed escape', () => {
    expect(passwordFromHash('#pw=100%')).toBe('100%');
  });
});
