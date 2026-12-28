/** A thing with a height in a column of a layered graph. A lane is where a link crosses the column. */
export interface LayerNode {
  height: number;
  isLane: boolean;
}

type Step<T> = readonly [from: T, to: T];

const CARD_GAP = 20;
const LANE_GAP = 14;
const SWEEPS = 12;
/** How much more a link that crosses columns wants to be straight. */
const LANE_WEIGHT = 6;
/** Under this, a link that is nearly straight looks like a mistake. */
const NEARLY_STRAIGHT = 14;

const average = (values: number[]) => values.reduce((sum, value) => sum + value, 0) / values.length;

/** The order of each column in which the fewest links cross. */
export function orderLayers<T extends LayerNode>(layers: T[][], steps: readonly Step<T>[]): T[][] {
  let current = layers;
  let best = layers;
  for (let sweep = 0; sweep < SWEEPS && countCrossings(best, steps) > 0; sweep++) {
    const forward = sweep % 2 === 0;
    const next = current.map((layer) => [...layer]);
    const indexes = forward ? next.keys() : [...next.keys()].reverse();
    for (const i of indexes) {
      const beside = next[forward ? i - 1 : i + 1];
      if (beside) {
        const rank = (node: T, own: number) => {
          const ranks = neighbours(node, steps, forward ? 'before' : 'after').map((other) => beside.indexOf(other));
          return ranks.length === 0 ? own : average(ranks);
        };
        const ranks = new Map(next[i].map((node, own) => [node, rank(node, own)]));
        next[i].sort((a, b) => ranks.get(a)! - ranks.get(b)!);
      }
    }
    swapNeighbours(next, steps);
    current = next;
    if (countCrossings(next, steps) < countCrossings(best, steps)) {
      best = next;
    }
  }
  return best;
}

function swapNeighbours<T>(layers: T[][], steps: readonly Step<T>[]): void {
  let crossings = countCrossings(layers, steps);
  for (let improved = true; improved; ) {
    improved = false;
    for (const layer of layers) {
      for (let i = 0; i + 1 < layer.length; i++) {
        [layer[i], layer[i + 1]] = [layer[i + 1], layer[i]];
        const swapped = countCrossings(layers, steps);
        if (swapped < crossings) {
          crossings = swapped;
          improved = true;
        } else {
          [layer[i], layer[i + 1]] = [layer[i + 1], layer[i]];
        }
      }
    }
  }
}

export function countCrossings<T>(layers: T[][], steps: readonly Step<T>[]): number {
  const place = new Map(layers.flatMap((layer, column) => layer.map((node, row) => [node, { column, row }] as const)));
  let count = 0;
  steps.forEach(([from, to], i) => {
    for (const [otherFrom, otherTo] of steps.slice(i + 1)) {
      const sameGap = place.get(from)!.column === place.get(otherFrom)!.column;
      if (sameGap && (place.get(from)!.row - place.get(otherFrom)!.row) * (place.get(to)!.row - place.get(otherTo)!.row) < 0) {
        count++;
      }
    }
  });
  return count;
}

function neighbours<T>(node: T, steps: readonly Step<T>[], side: 'before' | 'after'): T[] {
  return side === 'before' ? steps.filter(([, to]) => to === node).map(([from]) => from) : steps.filter(([from]) => from === node).map(([, to]) => to);
}

/** The middle of each node, level with those it is linked to as far as its column leaves room. */
export function placeLayers<T extends LayerNode>(layers: T[][], steps: readonly Step<T>[]): Map<T, number> {
  const middles = new Map<T, number>();
  for (const layer of layers) {
    let bottom = 0;
    layer.forEach((node, i) => {
      const middle = i === 0 ? node.height / 2 : bottom + gapBetween(layer[i - 1], node) + node.height / 2;
      middles.set(node, middle);
      bottom = middle + node.height / 2;
    });
  }
  const weight = (a: T, b: T) => (a.isLane || b.isLane ? LANE_WEIGHT : 1);
  for (let sweep = 0; sweep < SWEEPS * 2; sweep++) {
    const order = sweep % 2 === 0 ? layers : [...layers].reverse();
    for (const layer of order) {
      const wishes = layer.map((node) => {
        const others = [...neighbours(node, steps, 'before'), ...neighbours(node, steps, 'after')];
        const total = others.reduce((sum, other) => sum + weight(node, other), 0);
        return { y: total === 0 ? middles.get(node)! : others.reduce((sum, other) => sum + weight(node, other) * middles.get(other)!, 0) / total, weight: Math.max(0.1, total) };
      });
      settle(layer, wishes).forEach((y, i) => middles.set(layer[i], y));
    }
  }
  straighten(layers, steps, middles);
  return middles;
}

const gapBetween = (a: LayerNode, b: LayerNode) => (a.isLane || b.isLane ? LANE_GAP : CARD_GAP);

/** The heights closest to those wished for that keep the order and the gaps: nodes that would collide move as one. */
function settle(layer: LayerNode[], wishes: { y: number; weight: number }[]): number[] {
  const offsets: number[] = [];
  layer.forEach((node, i) => offsets.push(i === 0 ? 0 : offsets[i - 1] + layer[i - 1].height / 2 + gapBetween(layer[i - 1], node) + node.height / 2));
  const blocks: { start: number; y: number; weight: number }[] = [];
  wishes.forEach((wish, i) => {
    let block = { start: i, y: wish.y - offsets[i], weight: wish.weight };
    while (blocks.length > 0 && blocks.at(-1)!.y > block.y) {
      const above = blocks.pop()!;
      const weight = above.weight + block.weight;
      block = { start: above.start, y: (above.y * above.weight + block.y * block.weight) / weight, weight };
    }
    blocks.push(block);
  });
  return layer.map((_, i) => blocks.filter((block) => block.start <= i).at(-1)!.y + offsets[i]);
}

/** Makes straight the links that nearly are, where the column leaves room. */
function straighten<T extends LayerNode>(layers: T[][], steps: readonly Step<T>[], middles: Map<T, number>): void {
  for (const layer of layers) {
    layer.forEach((node, i) => {
      const y = middles.get(node)!;
      const goal = neighbours(node, steps, 'before')
        .map((other) => middles.get(other)!)
        .filter((other) => Math.abs(other - y) < NEARLY_STRAIGHT)
        .sort((a, b) => Math.abs(a - y) - Math.abs(b - y))[0];
      const above = layer[i - 1];
      const below = layer[i + 1];
      const clears = (a: T, b: T, aY: number, bY: number) => bY - aY >= a.height / 2 + b.height / 2 + gapBetween(a, b) - 6;
      if (goal !== undefined && (!above || clears(above, node, middles.get(above)!, goal)) && (!below || clears(node, below, goal, middles.get(below)!))) {
        middles.set(node, goal);
      }
    });
  }
}
