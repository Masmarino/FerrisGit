import { DashboardResponse } from './dashboard.service';
import { dashboardIssue as issue, dashboardMergeRequest as mr, EMPTY_DASHBOARD, waitingJob } from './testing';
import { awaited, mayHoldMore, todos } from './todo';

const of = (fields: Partial<DashboardResponse>): DashboardResponse => ({ ...EMPTY_DASHBOARD, ...fields });
const approved = { mergeable: true, approvedBy: ['ines'] };

describe('todos', () => {
  it('puts the quickest first: merging, launching, reviewing the smallest, fixing, then issues', () => {
    const data = of({
      assignedIssues: [issue({ number: 5 }), issue({ number: 6, status: 'in_progress' })],
      authoredMergeRequests: [mr({ id: 'broken', pipeline: { id: 'p', status: 'failed' } })],
      mergeRequestsToReview: [mr({ id: 'big', changes: { files: 9, additions: 300, deletions: 0 } }), mr({ id: 'small' }), mr({ id: 'ready', ...approved })],
      waitingJobs: [waitingJob()],
    });

    expect(todos(data).map((todo) => [todo.key, todo.action])).toEqual([
      ['mr-ready', 'merge'],
      ['job-j1', 'launch'],
      ['mr-small', 'review'],
      ['mr-big', 'review'],
      ['mr-broken', 'fix'],
      ['issue-i6', 'continue'],
      ['issue-i5', 'start'],
    ]);
  });

  it('says who approved and what is left', () => {
    const [todo] = todos(of({ mergeRequestsToReview: [mr({ id: 'a', mergeable: true, approvedBy: ['ines', 'sacha'] })] }));

    expect(todo.reason).toBe('ines et sacha ont approuvé. Il ne manque que vous.');
    expect(todo.where).toBe('noa dans atelier/meteo');
    expect(todo.steps.map((step) => step.state)).toEqual(['done', 'done', 'here']);
  });

  it('asks for a review rather than a merge from someone who may not merge, or while nobody approved', () => {
    const actions = (fields: Parameters<typeof mr>[0]) => todos(of({ mergeRequestsToReview: [mr(fields)] })).map((todo) => todo.action);

    expect(actions({ id: 'a', ...approved, canMerge: false })).toEqual(['review']);
    expect(actions({ id: 'a', mergeable: true })).toEqual(['review']);
    expect(actions({ id: 'a', ...approved, pipeline: { id: 'p', status: 'running' } })).toEqual(['review']);
  });

  it('merges one of its own without an approval when the repository asks for none', () => {
    const [todo] = todos(of({ authoredMergeRequests: [mr({ id: 'a', mergeable: true, pipeline: null })] }));

    expect(todo.action).toBe('merge');
    expect(todo.where).toBe('atelier/meteo');
    expect(todo.steps.map((step) => step.state)).toEqual(['here']);
  });

  it('gives back to its author one that asks for changes', () => {
    const [todo] = todos(of({ authoredMergeRequests: [mr({ id: 'a', ...approved, changesRequestedBy: ['ines'] })] }));

    expect(todo.action).toBe('fix');
    expect(todo.reason).toBe('ines demande des changements.');
  });
});

describe('awaited', () => {
  const reasons = (fields: Partial<DashboardResponse>) => awaited(of(fields)).map((item) => item.reason);

  it('says what each of the reader\'s merge requests waits for', () => {
    expect(
      reasons({
        authoredMergeRequests: [mr({ id: 'a' }), mr({ id: 'b', pipeline: { id: 'p', status: 'running' } }), mr({ id: 'c', ...approved, canMerge: false }), mr({ id: 'd', ...approved })],
      }),
    ).toEqual(['Attend une relecture', 'La pipeline tourne', "Attend qu'un Mainteneur fusionne"]);
  });

  it('leaves to its author one that failed or was sent back, and does not ask for its review', () => {
    const mergeRequestsToReview = [mr({ id: 'a', pipeline: { id: 'p', status: 'failed' } }), mr({ id: 'b', changesRequestedBy: ['ines'] })];

    expect(reasons({ mergeRequestsToReview })).toEqual(['noa doit corriger la pipeline', 'noa reprend les changements demandés']);
    expect(todos(of({ mergeRequestsToReview }))).toEqual([]);
  });

  it('follows the issues the reader opened, except those the reader is on', () => {
    const mine = issue({ number: 1 });
    expect(reasons({ assignedIssues: [mine], authoredIssues: [mine, issue({ number: 2, assignee: { id: 'u', username: 'noa' } }), issue({ number: 3 })] })).toEqual([
      "noa s'en occupe",
      "Personne ne s'en occupe encore",
    ]);
  });
});

describe('mayHoldMore', () => {
  it('is true once a list comes back full', () => {
    expect(mayHoldMore(of({ assignedIssues: Array.from({ length: 19 }, (_, i) => issue({ number: i })) }))).toBe(false);
    expect(mayHoldMore(of({ assignedIssues: Array.from({ length: 20 }, (_, i) => issue({ number: i })) }))).toBe(true);
  });
});
