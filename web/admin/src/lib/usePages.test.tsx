import { fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { expect, it, vi } from 'vitest';
import { type Page, usePages } from './usePages';

function List({ load, name }: { load: (offset: number) => Promise<Page<number>>; name: string }) {
  const { items, more } = usePages(load, (n) => n, [name]);
  return <button onClick={more ?? undefined}>{items?.join(',') ?? 'loading'}</button>;
}
const shows = (text: string) => waitFor(() => expect(screen.getByRole('button').textContent).toBe(text));

it('leaves out items that moved to the next page meanwhile', async () => {
  const load = vi.fn(async (offset: number) => (offset === 0 ? { items: [3, 2], next_offset: 2 } : { items: [2, 1], next_offset: null }));
  render(<List load={load} name="a" />);
  await shows('3,2');
  fireEvent.click(screen.getByRole('button'));
  await shows('3,2,1');
});

it('drops an answer for the list before', async () => {
  let late: (page: Page<number>) => void = () => {};
  const view = render(<List load={() => new Promise((r) => (late = r))} name="a" />);
  view.rerender(<List load={async () => ({ items: [7], next_offset: null })} name="b" />);
  await shows('7');
  late({ items: [1], next_offset: null });
  await Promise.resolve();
  await shows('7');
});
