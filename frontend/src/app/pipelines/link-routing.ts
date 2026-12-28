export type Point = [x: number, y: number];

/** A card of a board made of columns, in the board's own coordinates. */
export interface RoutedBox {
  id: string;
  column: number;
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface RoutedLink {
  from: string;
  to: string;
  d: string;
  /** Half way of its last curve, before the job that waits. */
  handle: Point;
}

/** The cards of one column that wait for the same jobs: their links share their way, and part at the end. */
interface Net {
  sources: RoutedBox[];
  targets: RoutedBox[];
  column: number;
  /** Where the links cross each column between a source and the targets, by source column then crossed column. */
  crossings: Map<string, number>;
}

interface Span {
  left: number;
  right: number;
}

const LANE_STEP = 5;
/** How far a link stays from the cards it goes between. */
const CLEARANCE = 4;
const BELOW = 10;
/** How much longer a way may be to avoid crossing one link. */
const CROSSING_COST = 70;

const middle = (box: RoutedBox) => box.top + box.height / 2;
const round = (value: number) => Math.round(value * 10) / 10;

/** A line from point to point: straight along a height, a curve that starts and ends level between two heights. */
export function linkPath(points: Point[]): string {
  return points.reduce((d, [x, y], i) => {
    if (i === 0) {
      return `M ${round(x)} ${round(y)}`;
    }
    const [fromX, fromY] = points[i - 1];
    const half = round((fromX + x) / 2);
    return round(fromY) === round(y) ? `${d} L ${round(x)} ${round(y)}` : `${d} C ${half} ${round(fromY)}, ${half} ${round(y)}, ${round(x)} ${round(y)}`;
  }, '');
}

/**
 * The way of each link from the right edge of the job waited for to the left edge of the job that waits. Links curve
 * between the columns, and cross a column between two cards: they never run over one. A link that doesn't go forward
 * is left out.
 */
export function routeLinks(boxes: readonly RoutedBox[], links: readonly { from: string; to: string }[]): RoutedLink[] {
  const byId = new Map(boxes.map((box) => [box.id, box]));
  const forward = links.flatMap(({ from, to }) => {
    const source = byId.get(from);
    const target = byId.get(to);
    return source && target && source.column < target.column ? [{ source, target }] : [];
  });
  const columns = columnSpans(boxes);
  const nets = groupIntoNets(forward);
  crossColumns(nets, boxes);

  return nets.flatMap((net) =>
    net.targets.flatMap((target) =>
      net.sources.map((source) => {
        const points: Point[] = [[source.left + source.width, middle(source)]];
        for (const [column, y] of crossingsFrom(net, source)) {
          const span = columns.get(column);
          if (span) {
            points.push([span.left, y], [span.right, y]);
          }
        }
        const [x, y] = points.at(-1)!;
        points.push([target.left, middle(target)]);
        return { from: source.id, to: target.id, d: linkPath(points), handle: [(x + target.left) / 2, (y + middle(target)) / 2] };
      }),
    ),
  );
}

function crossingsFrom(net: Net, source: RoutedBox): [column: number, y: number][] {
  return Array.from({ length: net.column - source.column - 1 }, (_, i) => source.column + 1 + i).map((column) => [column, net.crossings.get(`${source.column}:${column}`)!]);
}

function columnSpans(boxes: readonly RoutedBox[]): Map<number, Span> {
  const spans = new Map<number, Span>();
  for (const box of boxes) {
    const span = spans.get(box.column);
    const right = box.left + box.width;
    spans.set(box.column, span ? { left: Math.min(span.left, box.left), right: Math.max(span.right, right) } : { left: box.left, right });
  }
  return spans;
}

function groupIntoNets(links: { source: RoutedBox; target: RoutedBox }[]): Net[] {
  const sourcesOf = new Map<RoutedBox, RoutedBox[]>();
  for (const { source, target } of links) {
    sourcesOf.set(target, [...(sourcesOf.get(target) ?? []), source]);
  }
  const nets = new Map<string, Net>();
  for (const [target, sources] of sourcesOf) {
    const key = JSON.stringify([target.column, ...sources.map((source) => source.id).sort()]);
    const net = nets.get(key);
    if (net) {
      net.targets.push(target);
    } else {
      nets.set(key, { sources, targets: [target], column: target.column, crossings: new Map() });
    }
  }
  return [...nets.values()];
}

/** What a link does between two columns: from one height to another. */
interface Step {
  net: Net;
  from: number;
  to: number;
}

const crosses = (a: Step, b: Step) => a.net !== b.net && (a.from - b.from) * (a.to - b.to) < 0;

/** Finds, in each column a net has to cross, a free space near its way where it crosses few other links. */
function crossColumns(nets: Net[], boxes: readonly RoutedBox[]): void {
  const taken = new Map<number, number[]>();
  const steps = new Map<number, Step[]>();
  const addStep = (column: number, step: Step) => steps.set(column, [...(steps.get(column) ?? []), step]);
  for (const net of nets) {
    for (const source of net.sources.filter((box) => box.column + 1 === net.column)) {
      net.targets.forEach((target) => addStep(source.column, { net, from: middle(source), to: middle(target) }));
    }
  }

  for (const net of nets) {
    const goal = average(net.targets.map(middle));
    for (const sourceColumn of new Set(net.sources.map((source) => source.column))) {
      let y = average(net.sources.filter((source) => source.column === sourceColumn).map(middle));
      for (let column = sourceColumn + 1; column < net.column; column++) {
        // Links of one net that cross the same column do it together.
        let free = [...net.crossings].find(([key]) => key.endsWith(`:${column}`))?.[1];
        if (free === undefined) {
          const used = taken.get(column) ?? [];
          const from = y;
          const cost = (to: number) => {
            const before = (steps.get(column - 1) ?? []).filter((other) => crosses({ net, from, to }, other)).length;
            const after = (steps.get(column) ?? []).filter((other) => crosses({ net, from: to, to: goal }, other)).length;
            return Math.abs(to - (from + goal) / 2) + CROSSING_COST * (before + after);
          };
          free = cheapest(freeHeights(boxes.filter((box) => box.column === column), used), cost) ?? (from + goal) / 2;
          taken.set(column, [...used, free]);
        }
        net.crossings.set(`${sourceColumn}:${column}`, free);
        addStep(column - 1, { net, from: y, to: free });
        y = free;
      }
      if (sourceColumn + 1 < net.column) {
        addStep(net.column - 1, { net, from: y, to: goal });
      }
    }
  }
}

interface Height {
  y: number;
  /** From the middle of the space between two cards. */
  offset: number;
}

/** Where a link can cross a column: between two cards, or below the last, away from the links already there. */
function freeHeights(cards: RoutedBox[], used: number[]): Height[] {
  const sorted = [...cards].sort((a, b) => a.top - b.top);
  return sorted
    .flatMap((card, i) => {
      const bottom = card.top + card.height;
      const next = sorted[i + 1];
      if (!next) {
        return Array.from({ length: used.length + 1 }, (_, lane) => ({ y: bottom + BELOW + lane * LANE_STEP, offset: lane * LANE_STEP }));
      }
      const lanes = Math.max(0, Math.floor((next.top - bottom - 2 * CLEARANCE) / LANE_STEP) + 1);
      return Array.from({ length: lanes }, (_, lane) => (lane - (lanes - 1) / 2) * LANE_STEP).map((shift) => ({ y: (bottom + next.top) / 2 + shift, offset: Math.abs(shift) }));
    })
    .filter(({ y }) => used.every((other) => Math.abs(other - y) >= LANE_STEP));
}

/** The middle of a space wins over its sides. */
function cheapest(heights: Height[], cost: (y: number) => number): number | undefined {
  return heights.map(({ y, offset }) => ({ y, cost: cost(y) + 3 * offset })).sort((a, b) => a.cost - b.cost)[0]?.y;
}

function average(values: number[]): number {
  return values.reduce((sum, value) => sum + value, 0) / values.length;
}
