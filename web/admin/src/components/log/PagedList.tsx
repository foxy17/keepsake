import type { ComponentChildren } from 'preact';
import { errorText } from '../../api';
import type { usePages } from '../../lib/usePages';

/** The error, loading, empty and "Show more" states around a paged list. */
export function PagedList<T>({ pages, empty, children }: {
  pages: ReturnType<typeof usePages<T>>;
  empty: string;
  children: (items: T[]) => ComponentChildren;
}) {
  const { items, error, busy, more } = pages;
  return (
    <>
      {error ? (
        <p class="error" role="alert">
          {errorText(error)}
        </p>
      ) : null}
      {items === null ? !error && <p class="muted">Loading…</p> : items.length === 0 ? <p class="muted">{empty}</p> : children(items)}
      {more && (
        <button class="btn wide ghost" onClick={more} disabled={busy}>
          {busy ? 'Loading…' : 'Show more'}
        </button>
      )}
    </>
  );
}
