import { countCrossings, orderLayers, placeLayers } from './layers';

const node = (id: string, height = 40, isLane = false) => ({ id, height, isLane });

describe('orderLayers', () => {
  it('puts the nodes in the order that keeps links from crossing', () => {
    const [a, b, c, d] = ['a', 'b', 'c', 'd'].map((id) => node(id));
    const layers = [
      [a, b],
      [c, d],
    ];
    const steps = [
      [a, d],
      [b, c],
    ] as const;

    expect(countCrossings(layers, steps)).toBe(1);
    expect(countCrossings(orderLayers(layers, steps), steps)).toBe(0);
    expect(layers[1]).toEqual([c, d]);
  });
});

describe('placeLayers', () => {
  it('puts a node level with the middle of those it is linked to, and keeps them apart', () => {
    const [a, b, c] = ['a', 'b', 'c'].map((id) => node(id));
    const middles = placeLayers(
      [[a, b], [c]],
      [
        [a, c],
        [b, c],
      ],
    );

    expect(middles.get(b)! - middles.get(a)!).toBeGreaterThanOrEqual(60);
    expect(middles.get(c)).toBeCloseTo((middles.get(a)! + middles.get(b)!) / 2);
  });

  it('makes a link that crosses a column straight', () => {
    const [from, to] = [node('from'), node('to')];
    const lane = node('lane', 0, true);
    const middles = placeLayers(
      [[from], [node('other', 80), lane], [to]],
      [
        [from, lane],
        [lane, to],
      ],
    );

    expect(middles.get(from)).toBeCloseTo(middles.get(lane)!);
    expect(middles.get(to)).toBeCloseTo(middles.get(lane)!);
  });
});
