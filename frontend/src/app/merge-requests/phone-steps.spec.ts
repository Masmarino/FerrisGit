import { MergeRequestSummary, ReviewSummary } from './merge-requests.service';
import { phoneSteps, PhoneStepsInput } from './phone-steps';

const pipeline = { id: 'p1', status: 'success', commitSha: 'a', sourceSha: 'b', createdAt: '2026-12-28T10:00:00Z', finishedAt: '2026-12-28T10:04:00Z' } as const;
const approved: ReviewSummary = {
  reviews: [{ username: 'ines', decision: 'approved', stale: false }] as ReviewSummary['reviews'],
  requiredApprovals: 1,
  liveApprovalCount: 1,
  blocked: false,
};

function steps(changes: Partial<PhoneStepsInput> = {}) {
  return phoneSteps({
    mergeRequest: { targetBranch: 'main', pipeline } as MergeRequestSummary,
    comparison: { commits: [{}, {}, {}] as never, behind: 0 },
    jobCount: 5,
    missingChecks: [],
    review: approved,
    mergeability: { mergeable: true, conditions: [] },
    openDiscussions: 2,
    ...changes,
  }).map(({ state, text, detail }) => [state, text, detail?.replaceAll('\u00a0', ' ')]);
}

describe('phoneSteps', () => {
  it('tells what the merge request brings, its checks, its reviews, then the merge', () => {
    expect(steps()).toEqual([
      ['done', '3 commits', 'à jour avec main'],
      ['done', 'Vérifications réussies', '5 jobs en 4 min'],
      ['done', 'Relue par ines', '1 approbation sur 1'],
      ['waiting', 'Prête à fusionner', '2 discussions encore ouvertes'],
    ]);
  });

  it('says what stops it, and does not call it ready', () => {
    const review: ReviewSummary = { ...approved, blocked: true, liveApprovalCount: 0, reviews: [{ username: 'sacha', decision: 'changes_requested', stale: false }] as ReviewSummary['reviews'] };
    expect(steps({ review, comparison: { commits: [{}] as never, behind: 2 }, mergeability: { mergeable: false, conditions: [] }, openDiscussions: 0 })).toEqual([
      ['done', '1 commit', '2 commits de retard sur main'],
      ['done', 'Vérifications réussies', '5 jobs en 4 min'],
      ['failed', 'Modifications demandées', 'par sacha'],
    ]);
  });

  it('leaves out what is not known', () => {
    expect(steps({ comparison: null, jobCount: null, review: null, mergeability: null, openDiscussions: 0 })).toEqual([['done', 'Vérifications réussies', undefined]]);
  });
});
