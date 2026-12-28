import { BranchGraph, BranchLane, CommitInfo } from '../repositories.service';
import { layoutGraph, ROW_HEIGHT, TRUNK_Y } from './graph-layout';

function commit(sha: string, day: number): CommitInfo {
  return { sha, message: sha, authorName: 'Alice', authorEmail: 'alice@example.com', committedAt: `2026-01-${String(day).padStart(2, '0')}T12:00:00Z` };
}

function lane(name: string, forkSha: string | null, mergeSha: string | null, ...commits: CommitInfo[]): BranchLane {
  return { name, forkSha, mergeSha, commits };
}

function graph(...branches: BranchLane[]): BranchGraph {
  const commits = [commit('t4', 20), commit('t3', 12), commit('t2', 5), commit('t1', 1)].map((c) => ({ ...c, tags: c.sha === 't2' ? ['v1'] : [] }));
  return { defaultBranch: 'main', commits, branches, openBranchCount: branches.filter((b) => !b.mergeSha).length };
}

const layout = (g: BranchGraph, width = 800) => layoutGraph(g, g.branches.filter((b) => !b.mergeSha), width);

describe('layoutGraph', () => {
  it('orders the commits of the default branch from left to right, with their tag', () => {
    const { trunk, rows, trunkStart } = layout(graph());

    expect([...trunk].sort((a, b) => a.x - b.x).map((dot) => dot.commit.sha)).toEqual(['t1', 't2', 't3', 't4']);
    expect(trunk.find((dot) => dot.commit.sha === 't2')!.tag).toBe('v1');
    expect(trunkStart).toBe(trunk.at(-1)!.x);
    expect(rows).toBe(0);
  });

  it('puts the branch that left the default one last closest to it', () => {
    const { open } = layout(graph(lane('old', 't1', null, commit('a', 6)), lane('recent', 't3', null, commit('b', 14))));

    expect(open.map((l) => [l.lane.name, l.y])).toEqual([
      ['recent', TRUNK_Y + ROW_HEIGHT],
      ['old', TRUNK_Y + 2 * ROW_HEIGHT],
    ]);
  });

  it('shares a row between a merged branch and one that starts after it, and never overlaps two', () => {
    const merged = lane('merged', 't1', 't3', commit('a', 6));
    const after = layout(graph(merged, lane('after', 't3', null, commit('b', 14))));
    expect([after.merged[0].row, after.open[0].row]).toEqual([1, 1]);

    const during = layout(graph(merged, lane('during', 't2', null, commit('b', 14))));
    expect([during.merged[0].row, during.open[0].row]).toEqual([1, 2]);
  });

  it('never draws a commit before its parent, whatever the clocks say', () => {
    const { open, trunk } = layout(graph(lane('late', 't4', null, commit('b', 2), commit('a', 3))));

    const [a, b] = open[0].dots;
    expect([a.commit.sha, b.commit.sha]).toEqual(['a', 'b']);
    expect(a.x).toBeGreaterThan(trunk.find((dot) => dot.commit.sha === 't4')!.x);
    expect(b.x).toBeGreaterThan(a.x);
  });

  it('starts a branch with no known fork at the edge', () => {
    expect(layout(graph(lane('pages', null, null, commit('a', 6)))).open[0].path).toMatch(/^M 0 /);
  });

  it('keeps only the latest commits when there is no room for all', () => {
    const { trunk, trunkStart } = layout(graph(), 40);

    expect(trunk.map((dot) => dot.commit.sha)).toEqual(['t4', 't3']);
    expect(trunkStart).toBe(0);
  });
});
