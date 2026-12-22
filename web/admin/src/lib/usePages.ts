import { useEffect, useRef, useState } from 'preact/hooks';

export interface Page<T> {
  items: T[];
  next_offset: number | null;
}

/**
 * A list loaded page by page. It starts again whenever `deps` change; answers for the previous
 * list that arrive after that are dropped. An item whose `keyOf` is already shown is left out:
 * activity between two loads moves items to a later page.
 */
export function usePages<T>(load: (offset: number) => Promise<Page<T>>, keyOf: (item: T) => string | number, deps: readonly unknown[]) {
  const [items, setItems] = useState<T[] | null>(null);
  const [next, setNext] = useState<number | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const list = useRef(0);

  async function fetchPage(offset: number, before: T[]) {
    const current = list.current;
    setBusy(true);
    setError(null);
    try {
      const page = await load(offset);
      if (current !== list.current) return;
      const shown = new Set(before.map(keyOf));
      setItems([...before, ...page.items.filter((item) => !shown.has(keyOf(item)))]);
      setNext(page.next_offset);
    } catch (e) {
      if (current === list.current) setError(e);
    } finally {
      if (current === list.current) setBusy(false);
    }
  }

  useEffect(() => {
    setItems(null);
    setNext(null);
    void fetchPage(0, []);
    return () => {
      list.current += 1;
    };
  }, deps);

  return {
    items,
    error,
    busy,
    /** Loads the next page; null when everything is shown. */
    more: next === null || items === null ? null : () => void (busy || fetchPage(next, items)),
  };
}
