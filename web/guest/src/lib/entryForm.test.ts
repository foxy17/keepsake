import type { EntryFields } from '@photofinder/shared';
import { describe, expect, it } from 'vitest';
import { entryProblems, entryRequest, entryRules, type EntryValues } from './entryForm';

const values = (v: Partial<EntryValues> = {}): EntryValues => ({ name: 'Mia', phone: '', email: '', password: 'rose', ...v });
const rules = (entry_fields: EntryFields, passwordless = false) => entryRules({ entry_fields, passwordless });

describe('entry form', () => {
  it('asks only for the name when the event asks for nothing else', () => {
    const r = rules({ phone: 'hidden', email: 'hidden' }, true);
    expect(Object.keys(entryProblems(values({ name: ' ', phone: 'x', password: '' }), r))).toEqual(['name']);
    expect(entryRequest(values({ phone: '987654', email: 'a@b.in' }), r)).toEqual({ name: 'Mia', password: '' });
  });

  it('lets optional boxes stay empty but not wrong', () => {
    const r = rules({ phone: 'optional', email: 'optional' });
    expect(entryProblems(values(), r)).toEqual({});
    expect(Object.keys(entryProblems(values({ phone: '123', email: 'mia' }), r))).toEqual(['phone', 'email']);
    expect(entryProblems(values({ phone: '९८७६५४३२१०', email: ' mia@example.com ' }), r)).toEqual({});
  });

  it('names every required box left empty', () => {
    const r = rules({ phone: 'required', email: 'required' });
    expect(Object.keys(entryProblems(values({ name: '', password: '' }), r))).toEqual(['name', 'phone', 'email', 'password']);
    expect(entryRequest(values({ phone: ' 98765 43210 ', email: 'm@x.in', password: ' rose ' }), r, 'tok')).toEqual({
      name: 'Mia', phone: '98765 43210', email: 'm@x.in', password: ' rose ', link: 'tok',
    });
  });
});
