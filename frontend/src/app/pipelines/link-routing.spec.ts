import { linkPath, routeLinks, RoutedBox } from './link-routing';

const WIDTH = 100;
const HEIGHT = 40;
const box = (id: string, column: number, row: number): RoutedBox => ({ id, column, left: column * 160, top: row * 60, width: WIDTH, height: HEIGHT });

/** Where the straight lines and the curves of a path start and end. A curve stays between its two ends. */
function ends(d: string): [number, number][] {
  return [...d.matchAll(/(?:[ML]|, )\s*(\S+) ([^\s,]+)(?= [LC]|$)/g)].map(([, x, y]) => [Number(x), Number(y)]);
}

/** The cards a link runs over, other than those it ties. */
function cardsUnder(d: string, boxes: RoutedBox[]): string[] {
  const points = ends(d);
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
    expect(routeLinks([box('a', 0, 0), box('b', 1, 0)], [{ from: 'a', to: 'b' }])).toEqual([{ from: 'a', to: 'b', d: 'M 100 20 L 160 20', handle: [130, 20] }]);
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

  it('leaves and arrives level, with a curve in between', () => {
    expect(linkPath([[0, 10], [60, 50], [100, 50]])).toBe('M 0 10 C 30 10, 30 50, 60 50 L 100 50');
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
