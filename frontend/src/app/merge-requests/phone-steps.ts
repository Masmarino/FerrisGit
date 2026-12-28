import { formatDuration } from '../pipelines/pipeline-helpers';
import { t, tn } from '../shared/i18n/translator';
import { BranchComparison, Mergeability, MergeRequestSummary, ReviewSummary } from './merge-requests.service';
import { ReviewStep } from './review-steps/review-steps';

export interface PhoneStepsInput {
  mergeRequest: MergeRequestSummary;
  comparison: BranchComparison | null;
  /** How many jobs its pipeline has, once known. */
  jobCount: number | null;
  /** The checks still missing, as steps. */
  missingChecks: ReviewStep[];
  review: ReviewSummary | null;
  mergeability: Mergeability | null;
  openDiscussions: number;
}

/** The way to the merge with room to say more on each step: what it brings, its checks, its reviews, the merge. */
export function phoneSteps({ mergeRequest, comparison, jobCount, missingChecks, review, mergeability, openDiscussions }: PhoneStepsInput): ReviewStep[] {
  const steps: ReviewStep[] = [];
  if (comparison) {
    const branch = mergeRequest.targetBranch;
    steps.push({
      state: 'done',
      text: tn('mergeRequests.steps.commits', comparison.commits.length),
      detail: comparison.behind === 0 ? t('mergeRequests.steps.upToDate', { branch }) : tn('mergeRequests.steps.behind', comparison.behind, { branch }),
    });
  }
  const pipeline = mergeRequest.pipeline;
  if (pipeline) {
    const failed = pipeline.status === 'failed' || pipeline.status === 'canceled';
    const passed = pipeline.status === 'success';
    steps.push({
      state: passed ? 'done' : failed ? 'failed' : 'waiting',
      text: passed ? t('mergeRequests.steps.checksPassed') : failed ? t('mergeRequests.steps.checksFailed') : t('mergeRequests.steps.checksRunning'),
      detail:
        jobCount !== null && pipeline.finishedAt
          ? tn('mergeRequests.steps.jobsIn', jobCount, { duration: formatDuration(Date.parse(pipeline.finishedAt) - Date.parse(pipeline.createdAt)) })
          : undefined,
    });
  }
  steps.push(...missingChecks);
  if (review) {
    steps.push(reviewStep(review));
  }
  const stillOpen = openDiscussions > 0 ? tn('mergeRequests.steps.stillOpen', openDiscussions) : undefined;
  if (mergeability?.mergeable && !review?.blocked) {
    steps.push({ state: 'waiting', text: t('mergeRequests.steps.ready'), detail: stillOpen });
  } else if (openDiscussions > 0) {
    steps.push({ state: 'todo', text: tn('mergeRequests.openDiscussions', openDiscussions) });
  }
  return steps;
}

function reviewStep(review: ReviewSummary): ReviewStep {
  const by = (decision: 'approved' | 'changes_requested') =>
    review.reviews
      .filter((one) => !one.stale && one.decision === decision)
      .map((one) => one.username)
      .join(', ');
  const opponents = by('changes_requested');
  if (review.blocked && opponents) {
    return { state: 'failed', text: t('mergeRequests.steps.changesRequested'), detail: t('mergeRequests.steps.byWhom', { names: opponents }), review: true };
  }
  const { liveApprovalCount: given, requiredApprovals: required } = review;
  const detail = required > 0 ? tn('mergeRequests.steps.approvalsOf', given, { required }) : given > 0 ? tn('mergeRequests.review.approvals', given) : undefined;
  return given > 0 && !review.blocked
    ? { state: 'done', text: t('mergeRequests.steps.reviewedBy', { names: by('approved') }), detail, review: true }
    : { state: review.blocked ? 'waiting' : 'todo', text: t('mergeRequests.steps.awaitingReview'), detail, review: true };
}
