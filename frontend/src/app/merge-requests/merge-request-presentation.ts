import { MergeRequestSummary, ReviewSummary, TimelineItem, UserRef } from './merge-requests.service';
import { t } from '../shared/i18n/translator';

export function authorName(author: UserRef | null): string {
  return author?.username ?? t('common.deletedUser');
}

export function mergeRequestEnd(mergeRequest: MergeRequestSummary): { verb: string; at: string } | null {
  if (mergeRequest.status === 'open' || !mergeRequest.closedAt) {
    return null;
  }
  return { verb: mergeRequest.status === 'merged' ? t('common.mergedVerb') : t('common.closedVerb'), at: mergeRequest.closedAt };
}

/** Everyone involved, once each: author, then commenters and reviewers in timeline order, then the remaining reviewers. Unresolvable users are skipped. */
export function participants(author: UserRef | null, timeline: TimelineItem[], reviews: ReviewSummary | null): UserRef[] {
  const people: (UserRef | null)[] = [author];
  for (const item of timeline) {
    if (item.type === 'comment') {
      people.push(item.author);
    } else if (item.type === 'thread') {
      people.push(item.root.author, ...item.replies.map((reply) => reply.author));
    } else if (item.type === 'event' && item.kind === 'review_submitted') {
      people.push(item.actor);
    }
  }
  for (const review of reviews?.reviews ?? []) {
    people.push({ id: review.userId, username: review.username });
  }
  const byId = new Map<string, UserRef>();
  for (const person of people) {
    if (person && !byId.has(person.id)) {
      byId.set(person.id, person);
    }
  }
  return [...byId.values()];
}
