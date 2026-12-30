import { firstValueFrom, of } from 'rxjs';

import { allPages } from './all-pages';

describe('allPages', () => {
  const entries = (from: number, count: number) => Array.from({ length: count }, (_, i) => ({ id: `${from + i}` }));

  it('asks for a single page when the first is not full', async () => {
    const load = vi.fn(() => of(entries(0, 3)));
    expect(await firstValueFrom(allPages(load))).toHaveLength(3);
    expect(load.mock.calls).toEqual([[1]]);
  });

  it('goes on until a page is not full, and keeps an entry that is in two pages once', async () => {
    const pages = [entries(0, 500), entries(499, 500), entries(999, 1)];
    const load = vi.fn((page: number) => of(pages[page - 1]));
    const all = await firstValueFrom(allPages(load));
    expect(all.map((entry) => entry.id)).toEqual(entries(0, 1000).map((entry) => entry.id));
    expect(load.mock.calls).toEqual([[1], [2], [3]]);
  });
});
