import type { EnterRequest, EventPublic, FieldRule } from '@photofinder/shared';

/** The boxes of the entry form, in the order shown. */
export const ENTRY_FIELDS = ['name', 'phone', 'email', 'password'] as const;
export type EntryField = (typeof ENTRY_FIELDS)[number];
export type EntryValues = Record<EntryField, string>;
export type EntryProblems = Partial<Record<EntryField, string>>;

// Same limits the server enforces (it answers 422 invalid beyond them).
export const NAME_MAX = 80;
export const CONTACT_MAX = 120;
// The characters `pf_core::phone` allows.
const PHONE = /^[\p{N}\s+\-().]+$/u;
const PHONE_MIN_DIGITS = 6;
const EMAIL = /^[^\s@]+@[^\s@]+$/;

/** What the event asks for in each box. */
export function entryRules(event: Pick<EventPublic, 'entry_fields' | 'passwordless'>): Record<EntryField, FieldRule> {
  return { name: 'required', ...event.entry_fields, password: event.passwordless ? 'hidden' : 'required' };
}

const MISSING: Record<EntryField, string> = {
  name: 'Please enter your name.',
  phone: 'Please enter your phone number.',
  email: 'Please enter your email address.',
  password: 'Please enter the event password.',
};

function malformed(field: EntryField, value: string): string | undefined {
  switch (field) {
    case 'name':
      return value.length > NAME_MAX ? 'That name is too long.' : undefined;
    case 'phone':
      return value.length <= CONTACT_MAX && PHONE.test(value) && value.replace(/\P{N}/gu, '').length >= PHONE_MIN_DIGITS
        ? undefined
        : 'Please enter a valid phone number.';
    case 'email':
      return value.length <= CONTACT_MAX && EMAIL.test(value) ? undefined : 'Please enter a valid email address.';
    case 'password':
      return undefined;
  }
}

/** What to fix before sending; hidden boxes are not checked. */
export function entryProblems(values: EntryValues, rules: Record<EntryField, FieldRule>): EntryProblems {
  const problems: EntryProblems = {};
  for (const field of ENTRY_FIELDS) {
    if (rules[field] === 'hidden') continue;
    // A password may have spaces around it.
    const value = field === 'password' ? values.password : values[field].trim();
    const problem = value ? malformed(field, value) : rules[field] === 'required' ? MISSING[field] : undefined;
    if (problem) problems[field] = problem;
  }
  return problems;
}

/** The request for a checked form; empty and hidden boxes are left out. */
export function entryRequest(values: EntryValues, rules: Record<EntryField, FieldRule>, link?: string): EnterRequest {
  const phone = rules.phone === 'hidden' ? '' : values.phone.trim();
  const email = rules.email === 'hidden' ? '' : values.email.trim();
  return {
    name: values.name.trim(),
    ...(phone && { phone }),
    ...(email && { email }),
    password: rules.password === 'hidden' ? '' : values.password,
    ...(link && { link }),
  };
}
