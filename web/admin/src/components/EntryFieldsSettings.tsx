import type { EntryFields, FieldRule } from '@photofinder/shared';

const FIELDS: { key: keyof EntryFields; label: string }[] = [
  { key: 'phone', label: 'Phone number' },
  { key: 'email', label: 'Email address' },
];

/** What new guests fill in, on every kind of link. `onChange` gets the whole new set. */
export function EntryFieldsSettings({ value, onChange }: {
  value: EntryFields;
  onChange: (fields: EntryFields, restore: () => void) => void;
}) {
  return (
    <fieldset class="entry-fields">
      <legend>What new guests fill in</legend>
      <p class="muted small">
        Name is always required. This applies to the album, personal, family and folder links. Guests who are already in are not asked again.
      </p>
      {FIELDS.map(({ key, label }) => (
        <label key={key} class="field inline">
          <span>{label}</span>
          <select
            data-testid={`setting-entry-${key}`}
            value={value[key]}
            onChange={(e) => {
              const el = e.currentTarget;
              onChange({ ...value, [key]: el.value as FieldRule }, () => (el.value = value[key]));
            }}
          >
            <option value="hidden">Don't ask</option>
            <option value="optional">Optional</option>
            <option value="required">Required</option>
          </select>
        </label>
      ))}
    </fieldset>
  );
}
