import { linkPath, Point } from '../link-routing';
import { groupByStage } from '../pipeline-helpers';
import { JobSummary } from '../pipelines.service';
import { orderLayers, placeLayers } from './layers';

export const ROW_HEIGHT = 40;
const TITLE_HEIGHT = 36;
const MIN_GAP = 44;
const MAX_GAP = 112;
/** What a card may take over the width of its text when there is room. */
const MAX_EXTRA_WIDTH = 48;

/** Jobs that wait for the same ones, and that the same ones wait for: one card, and one link for all. */
export interface GraphCard {
  id: string;
  jobs: JobSummary[];
  left: number;
  top: number;
  width: number;
  height: number;
  /** Whether links arrive on its left, and leave from its right. */
  hasLinksIn: boolean;
  hasLinksOut: boolean;
}

export interface GraphLink {
  from: string;
  to: string;
  d: string;
}

export interface GraphLayout {
  stages: { name: string; left: number }[];
  cards: GraphCard[];
  links: GraphLink[];
  width: number;
  height: number;
}

/** A card, or the place a link takes in a column it crosses. */
interface Node {
  id: string;
  column: number;
  jobs: JobSummary[];
  height: number;
  isLane: boolean;
}

/**
 * A column per stage, more when jobs of one stage wait for each other. A link that crosses columns has its own place
 * in each, as a card does, so it never runs under one. `textWidth` is the room a job needs to be read whole.
 */
export function layoutJobs(jobs: JobSummary[], dependencies: Map<string, JobSummary[]>, availableWidth: number, textWidth: (job: JobSummary) => number): GraphLayout {
  const stages = groupByStage(jobs).map((stage) => ({ name: stage.name, levels: levels(stage.jobs, dependencies) }));
  const columns = stages.flatMap((stage) => stage.levels);
  const cards = columns.flatMap((column, i) => groupJobs(column, jobs, dependencies).map((group): Node => ({ id: group[0].id, column: i, jobs: group, height: group.length * ROW_HEIGHT, isLane: false })));
  const { layers, steps, ways } = crossColumns(cards, columns.length, dependencies);

  const ordered = orderLayers(layers, steps);
  const middles = placeLayers(ordered, steps);
  const highest = Math.min(0, ...cards.map((card) => middles.get(card)! - card.height / 2));
  const middle = (node: Node) => TITLE_HEIGHT + middles.get(node)! - highest;

  const { lefts, widths } = shareWidth(
    columns.map((column) => Math.max(...column.map(textWidth))),
    availableWidth,
  );
  const right = (column: number) => lefts[column] + widths[column];
  let column = 0;
  return {
    stages: stages.map((stage) => {
      const left = lefts[column];
      column += stage.levels.length;
      return { name: stage.name, left };
    }),
    cards: cards.map((card) => ({
      id: card.id,
      jobs: card.jobs,
      left: lefts[card.column],
      top: middle(card) - card.height / 2,
      width: widths[card.column],
      height: card.height,
      hasLinksIn: ways.some((way) => way.at(-1) === card),
      hasLinksOut: ways.some((way) => way[0] === card),
    })),
    links: ways.map((way) => {
      const points = way.flatMap((node, i): Point[] => [...(i > 0 ? [[lefts[node.column], middle(node)] as Point] : []), ...(i < way.length - 1 ? [[right(node.column), middle(node)] as Point] : [])]);
      return { from: way[0].id, to: way.at(-1)!.id, d: linkPath(points) };
    }),
    width: columns.length === 0 ? 0 : right(columns.length - 1),
    height: Math.max(TITLE_HEIGHT, ...ordered.flat().map((node) => middle(node) + node.height / 2)),
  };
}

/** The jobs of a stage that can start together, then those that wait for them. */
function levels(jobs: JobSummary[], dependencies: Map<string, JobSummary[]>): JobSummary[][] {
  const result: JobSummary[][] = [];
  let left = jobs;
  while (left.length > 0) {
    const ready = left.filter((job) => !(dependencies.get(job.id) ?? []).some((need) => left.includes(need)));
    // Jobs that wait for each other can't run; they still have to show.
    const level = ready.length > 0 ? ready : left;
    result.push(level);
    left = left.filter((job) => !level.includes(job));
  }
  return result;
}

function groupJobs(column: JobSummary[], jobs: JobSummary[], dependencies: Map<string, JobSummary[]>): JobSummary[][] {
  const groups = new Map<string, JobSummary[]>();
  for (const job of column) {
    const needs = (dependencies.get(job.id) ?? []).map((need) => need.id).sort();
    const waiting = jobs.filter((other) => dependencies.get(other.id)?.includes(job)).map((other) => other.id);
    const key = JSON.stringify([needs, waiting]);
    groups.set(key, [...(groups.get(key) ?? []), job]);
  }
  return [...groups.values()];
}

/** The way of each link, column after column. All that leaves one card goes together until the last column it shares. */
function crossColumns(cards: Node[], columnCount: number, dependencies: Map<string, JobSummary[]>): { layers: Node[][]; steps: [Node, Node][]; ways: Node[][] } {
  const layers = Array.from({ length: columnCount }, (_, column) => cards.filter((card) => card.column === column));
  const cardOf = new Map(cards.flatMap((card) => card.jobs.map((job) => [job.id, card] as const)));
  const lanes = new Map<string, Node>();
  const laneOf = (source: Node, column: number) => {
    const key = `${source.id}:${column}`;
    let lane = lanes.get(key);
    if (!lane) {
      lane = { id: key, column, jobs: [], height: 0, isLane: true };
      lanes.set(key, lane);
      layers[column].push(lane);
    }
    return lane;
  };

  const ways = cards.flatMap((target) =>
    [...new Set((dependencies.get(target.jobs[0].id) ?? []).flatMap((need) => cardOf.get(need.id) ?? []))]
      .filter((source) => source.column < target.column)
      .map((source) => [source, ...Array.from({ length: target.column - source.column - 1 }, (_, i) => laneOf(source, source.column + 1 + i)), target]),
  );
  const steps = new Map(ways.flatMap((way) => way.slice(1).map((node, i): [string, [Node, Node]] => [`${way[i].id}>${node.id}`, [way[i], node]])));
  return { layers, steps: [...steps.values()], ways };
}

/** Room goes to the links first, then to the cards. */
function shareWidth(needed: number[], available: number): { lefts: number[]; widths: number[] } {
  const total = needed.reduce((sum, width) => sum + width, 0);
  const gaps = Math.max(1, needed.length - 1);
  const gap = Math.floor(Math.min(MAX_GAP, Math.max(MIN_GAP, (available - total) / gaps)));
  const extra = Math.floor(Math.min(MAX_EXTRA_WIDTH, Math.max(0, (available - total - gap * (needed.length - 1)) / needed.length)));
  const widths = needed.map((width) => width + extra);
  let left = 0;
  const lefts = widths.map((width) => {
    const start = left;
    left += width + gap;
    return start;
  });
  return { lefts, widths };
}
