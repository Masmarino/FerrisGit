import { routeLinks, RoutedBox } from './link-routing';

const WIDTH = 100;
const HEIGHT = 40;
const box = (id: string, column: number, row: number): RoutedBox => ({ id, column, left: column * 160, top: row * 60, width: WIDTH, height: HEIGHT });

/** The corners of a path, its roundings left out. */
function corners(d: string): [number, number][] {
  const found = d.replace(/Q (\S+) (\S+) \S+ \S+/g, 'C $1 $2');
  const points = [...found.matchAll(/([MLC]) (\S+) (\S+)/g)].map(([, kind, x, y]) => ({ kind, point: [Number(x), Number(y)] as [number, number] }));
  return points.filter(({ kind }, i) => kind !== 'L' || i === points.length - 1).map(({ point }) => point);
}

/** The cards a link runs over, other than those it ties. */
function cardsUnder(d: string, boxes: RoutedBox[]): string[] {
  const points = corners(d);
  return boxes
    .filter((card) =>
      points.slice(1).some(([x2, y2], i) => {
        const [x1, y1] = points[i];
        return Math.max(x1, x2) > card.left && Math.min(x1, x2) < card.left + card.width && Math.max(y1, y2) > card.top && Math.min(y1, y2) < card.top + card.height;
      }),
    )
    .map((card) => card.id);
}

describe('routeLinks', () => {
  it('goes straight between two jobs side by side', () => {
    expect(routeLinks([box('a', 0, 0), box('b', 1, 0)], [{ from: 'a', to: 'b' }])).toEqual([{ from: 'a', to: 'b', d: 'M 100 20 L 160 20' }]);
  });

  it('never runs over a card, however many columns it crosses', () => {
    const boxes = [box('compile', 0, 0), box('site', 0, 1), box('unit', 1, 0), box('lint', 1, 1), box('e2e', 1, 2), box('image', 2, 0), box('docs', 2, 1), box('deploy', 3, 0), box('notify', 3, 1)];
    const links = [
      ['compile', 'unit'],
      ['compile', 'lint'],
      ['compile', 'e2e'],
      ['site', 'e2e'],
      ['site', 'docs'],
      ['site', 'deploy'],
      ['unit', 'image'],
      ['lint', 'deploy'],
      ['image', 'deploy'],
      ['docs', 'notify'],
      ['compile', 'notify'],
    ].map(([from, to]) => ({ from, to }));

    const routes = routeLinks(boxes, links);

    expect(routes).toHaveLength(links.length);
    for (const route of routes) {
      expect(`${route.from}>${route.to}: ${cardsUnder(route.d, boxes).join()}`).toBe(`${route.from}>${route.to}: `);
    }
  });

  it('gives links to different jobs their own tracks, and the same one to jobs that wait for the same ones', () => {
    const boxes = [box('a', 0, 0), box('b', 0, 1), box('c', 1, 0), box('d', 1, 1), box('e', 1, 2)];
    const track = (routes: { from: string; to: string; d: string }[], from: string, to: string) => corners(routes.find((route) => route.from === from && route.to === to)!.d)[1][0];

    const routes = routeLinks(boxes, [
      { from: 'a', to: 'd' },
      { from: 'a', to: 'e' },
      { from: 'b', to: 'c' },
    ]);

    expect(track(routes, 'a', 'd')).toBe(track(routes, 'a', 'e'));
    expect(track(routes, 'b', 'c')).not.toBe(track(routes, 'a', 'd'));
  });

  it('does not lay a link over another when two of them swap heights', () => {
    const boxes = [box('a', 0, 0), box('b', 0, 1), box('c', 1, 0), box('d', 1, 1)];
    const [down, up] = routeLinks(boxes, [
      { from: 'a', to: 'd' },
      { from: 'b', to: 'c' },
    ]);
    const horizontals = (d: string) => corners(d).flatMap((point, i, all) => (i > 0 && all[i - 1][1] === point[1] ? [{ y: point[1], from: Math.min(all[i - 1][0], point[0]), to: Math.max(all[i - 1][0], point[0]) }] : []));

    for (const a of horizontals(down.d)) {
      for (const b of horizontals(up.d)) {
        expect(a.y === b.y && a.from < b.to && b.from < a.to).toBe(false);
      }
    }
  });

  it('leaves out a link that goes back, and one to a job that is not there', () => {
    expect(
      routeLinks(
        [box('a', 0, 0), box('b', 1, 0)],
        [
          { from: 'b', to: 'a' },
          { from: 'ghost', to: 'b' },
        ],
      ),
    ).toEqual([]);
  });
});
