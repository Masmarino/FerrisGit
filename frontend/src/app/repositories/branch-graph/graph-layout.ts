import { BranchGraph, BranchLane, CommitInfo } from '../repositories.service';

export const ROW_HEIGHT = 48;
export const TRUNK_Y = 44;

const MIN_GAP = 18;
const MIN_TICK_GAP = 88;
const MAX_CURVE = 44;
/** The server cuts the default branch there. */
const TRUNK_LIMIT = 40;
const MERGED_ROWS = [1, 2];

export interface GraphDot {
  x: number;
  commit: CommitInfo;
}

export interface TrunkDot extends GraphDot {
  tag: string | null;
}

export interface LaidOutLane {
  lane: BranchLane;
  /** 1 is the first row under the default branch. */
  row: number;
  y: number;
  path: string;
  dots: GraphDot[];
  author: string;
}

export interface GraphLayout {
  /** Where the default branch starts: its first commit, or the edge when it goes on before. */
  trunkStart: number;
  trunk: TrunkDot[];
  open: LaidOutLane[];
  merged: LaidOutLane[];
  ticks: { x: number; date: string }[];
  rows: number;
  height: number;
}

/**
 * Places each commit in its own column, oldest first, so that a burst of commits stays readable. The right edge is
 * today: the default branch and the open branches reach it.
 */
export function layoutGraph(graph: BranchGraph, openLanes: BranchLane[], width: number): GraphLayout {
  const mergedLanes = graph.branches.filter((lane) => lane.mergeSha !== null);
  const all = inOrder(graph, [...mergedLanes, ...openLanes]);
  const shown = all.slice(-Math.max(1, Math.floor(width / MIN_GAP)));
  const hasOlder = shown.length < all.length || graph.commits.length >= TRUNK_LIMIT;
  const gap = width / shown.length;
  const x = new Map(shown.map((commit, i) => [commit.sha, i * gap + Math.min(8, gap / 2)]));
  const at = (sha: string | null) => (sha === null ? undefined : x.get(sha));
  const dots = (commits: CommitInfo[]): GraphDot[] => commits.flatMap((commit) => (x.has(commit.sha) ? [{ x: x.get(commit.sha)!, commit }] : []));

  const place = (lane: BranchLane, row: number): LaidOutLane => {
    const y = TRUNK_Y + row * ROW_HEIGHT;
    const laneDots = dots(lane.commits).reverse();
    return { lane, row, y, dots: laneDots, author: lane.commits.at(-1)?.authorName ?? '', path: lanePath(at(lane.forkSha), laneDots, at(lane.mergeSha), y, width) };
  };

  const start = (lane: BranchLane) => at(lane.forkSha) ?? 0;
  const taken: { row: number; from: number; to: number }[] = [];
  const isFree = (row: number, from: number, to: number) => taken.every((span) => span.row !== row || span.to <= from || span.from >= to);

  // The merged branches stay close to the default one, which they go back to.
  const merged: LaidOutLane[] = [];
  for (const lane of mergedLanes) {
    const from = start(lane);
    const to = at(lane.mergeSha);
    const row = to === undefined || lane.commits.length === 0 ? undefined : MERGED_ROWS.find((candidate) => isFree(candidate, from, to));
    if (row !== undefined) {
      taken.push({ row, from, to: to! });
      merged.push(place(lane, row));
    }
  }

  // The latest to leave the default branch comes first, so that no open branch crosses another.
  const open: LaidOutLane[] = [];
  let row = 1;
  for (const lane of [...openLanes].sort((a, b) => start(b) - start(a))) {
    while (!isFree(row, start(lane), width)) row++;
    open.push(place(lane, row));
    taken.push({ row: row++, from: start(lane), to: width });
  }

  const rows = Math.max(0, ...taken.map((span) => span.row));
  const trunk = dots(graph.commits);
  return {
    trunkStart: hasOlder ? 0 : (trunk.at(-1)?.x ?? 0),
    trunk: trunk.map((dot) => ({ ...dot, tag: (dot.commit as BranchGraph['commits'][number]).tags[0] ?? null })),
    open,
    merged,
    ticks: ticks(shown, x, width),
    rows,
    height: TRUNK_Y + rows * ROW_HEIGHT + 24,
  };
}

/** By date, except that a commit never comes before its parent: clocks differ from one computer to another. */
function inOrder(graph: BranchGraph, lanes: BranchLane[]): CommitInfo[] {
  const commits = new Map<string, CommitInfo>();
  const edges: [string, string][] = [];
  const add = (newestFirst: CommitInfo[], forkSha: string | null) => {
    newestFirst.forEach((commit, i) => {
      commits.set(commit.sha, commit);
      const parent = newestFirst[i + 1]?.sha ?? forkSha;
      if (parent) edges.push([parent, commit.sha]);
    });
  };
  add(graph.commits, null);
  for (const lane of lanes) {
    add(lane.commits, lane.forkSha);
    if (lane.mergeSha && lane.commits.length > 0) edges.push([lane.commits[0].sha, lane.mergeSha]);
  }

  const key = new Map([...commits].map(([sha, commit]) => [sha, Date.parse(commit.committedAt)]));
  for (let changed = true, pass = 0; changed && pass < commits.size; pass++) {
    changed = false;
    for (const [parent, child] of edges) {
      const after = key.get(parent);
      if (after !== undefined && key.has(child) && key.get(child)! <= after) {
        key.set(child, after + 1);
        changed = true;
      }
    }
  }
  return [...commits.values()].sort((a, b) => key.get(a.sha)! - key.get(b.sha)!);
}

function lanePath(fork: number | undefined, dots: GraphDot[], merge: number | undefined, y: number, width: number): string {
  const first = dots[0]?.x ?? width;
  const last = dots.at(-1)?.x ?? 0;
  let path = `M 0 ${y}`;
  if (fork !== undefined) {
    const bend = Math.min(first - fork, MAX_CURVE);
    path = `M ${fork} ${TRUNK_Y} C ${fork + bend / 2} ${TRUNK_Y} ${fork + bend / 2} ${y} ${fork + bend} ${y}`;
  }
  if (merge === undefined) {
    return `${path} H ${width}`;
  }
  const bend = Math.min(merge - last, MAX_CURVE);
  return `${path} H ${merge - bend} C ${merge - bend / 2} ${y} ${merge - bend / 2} ${TRUNK_Y} ${merge} ${TRUNK_Y}`;
}

/** A date where the day changes, as long as there is room to read it. */
function ticks(commits: CommitInfo[], x: Map<string, number>, width: number): { x: number; date: string }[] {
  const day = (commit: CommitInfo) => new Date(commit.committedAt).toDateString();
  const result: { x: number; date: string }[] = [];
  commits.forEach((commit, i) => {
    const at = x.get(commit.sha)!;
    const isNew = i === 0 || day(commit) !== day(commits[i - 1]);
    if (isNew && at <= width - MIN_TICK_GAP / 2 && at - (result.at(-1)?.x ?? -MIN_TICK_GAP) >= MIN_TICK_GAP) {
      result.push({ x: at, date: commit.committedAt });
    }
  });
  return result;
}
