import { statusPresentation } from '../shared/layout/status-badge/status-badge';
import { t, tn } from '../shared/i18n/translator';
import { MergeCondition, Mergeability, MergeRequestSummary, ReviewSummary } from './merge-requests.service';
import { reviewStatus } from './review-status';
import { ReviewStep } from './review-steps/review-steps';

/** A condition of the merge in the reader's language. */
export function conditionText(condition: MergeCondition): string {
  switch (condition.kind) {
    case 'approvals':
      return t('mergeRequests.conditions.approvals', { given: condition.given, required: condition.required });
    case 'noChangesRequested':
      return condition.met ? t('mergeRequests.conditions.noChangesRequested') : t('mergeRequests.conditions.changesRequestedBy', { users: condition.requestedBy.join(', ') });
    case 'check': {
      const status = condition.status === null ? t('mergeRequests.conditions.notRun') : condition.status === 'skipped' ? t('mergeRequests.conditions.skipped') : statusPresentation('pipeline', condition.status).label;
      return t('mergeRequests.conditions.check', { name: condition.name, status });
    }
  }
}

/** The checks the merge still waits for. The approvals have a step of their own. */
export function missingChecks(mergeability: Mergeability | null): ReviewStep[] {
  return (mergeability?.conditions ?? []).flatMap((condition) =>
    condition.kind === 'check' && !condition.met
      ? [{ state: condition.status === 'failed' || condition.status === 'canceled' ? ('failed' as const) : ('waiting' as const), text: conditionText(condition) }]
      : [],
  );
}

export interface MergeStepsInput {
  pipeline: MergeRequestSummary['pipeline'];
  missingChecks: ReviewStep[];
  review: ReviewSummary | null;
  mergeability: Mergeability | null;
  openDiscussions: number;
}

/** The way to the merge on one line: its pipeline, the reviews, the discussions, then the merge itself. */
export function mergeSteps({ pipeline, missingChecks, review: summary, mergeability, openDiscussions }: MergeStepsInput): ReviewStep[] {
  const steps: ReviewStep[] = [];
  if (pipeline) {
    const failed = pipeline.status === 'failed' || pipeline.status === 'canceled';
    steps.push({ state: pipeline.status === 'success' ? 'done' : failed ? 'failed' : 'waiting', text: t('mergeRequests.steps.pipeline', { status: statusPresentation('pipeline', pipeline.status).label }) });
  }
  steps.push(...missingChecks);
  const review = reviewStatus(summary);
  if (review) {
    steps.push({ state: review.tone === 'warning' ? 'failed' : review.blocked ? 'waiting' : review.tone === 'success' ? 'done' : 'todo', text: review.text, review: true });
  }
  if (openDiscussions > 0) {
    steps.push({ state: 'waiting', text: tn('mergeRequests.openDiscussions', openDiscussions) });
  }
  if (mergeability?.mergeable && !summary?.blocked) {
    steps.push({ state: openDiscussions > 0 ? 'todo' : 'waiting', text: t('mergeRequests.steps.ready') });
  }
  return steps;
}
