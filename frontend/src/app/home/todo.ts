import { SearchRepositoryRef } from '../search/search.service';
import { activeLocale, t, tn } from '../shared/i18n/translator';
import { DashboardIssue, DashboardMergeRequest, DashboardResponse, WaitingJob } from './dashboard.service';

/** The API gives at most this many items per list. */
const CAP = 20;

export interface TodoStep {
  /** `here` is what awaits the reader. */
  state: 'done' | 'here' | 'failed' | 'todo';
  label: string;
}

interface TodoBase {
  key: string;
  title: string;
  /** Whose work it is; without one, `icon` stands in. */
  person: string | null;
  icon: string;
  where: string;
  /** Why it awaits the reader. */
  reason: string;
  steps: TodoStep[];
  link: string[];
  changes: DashboardMergeRequest['changes'];
}

export type Todo = TodoBase &
  ({ action: 'merge' | 'review' | 'fix'; mergeRequest: DashboardMergeRequest } | { action: 'launch'; job: WaitingJob } | { action: 'start' | 'continue'; issue: DashboardIssue });

/** Something of the reader's that someone else has to move. */
export interface Awaited {
  key: string;
  title: string;
  person: string | null;
  icon: string;
  reason: string;
  link: string[];
}

/** Quickest first. */
const ORDER: readonly Todo['action'][] = ['merge', 'launch', 'review', 'fix', 'continue', 'start'];

export function changedLines(changes: DashboardMergeRequest['changes']): number {
  return changes ? changes.additions + changes.deletions : 0;
}

const pathOf = (repository: SearchRepositoryRef) => repository.path.join('/');
const pageOf = (repository: SearchRepositoryRef, ...rest: string[]) => ['/repositories', ...repository.path, '-', ...rest];
const names = (people: string[]) => new Intl.ListFormat(activeLocale(), { type: 'conjunction' }).format(people);

function pipelineFailed(mr: DashboardMergeRequest): boolean {
  return mr.pipeline?.status === 'failed' || mr.pipeline?.status === 'canceled';
}

function pipelineOver(mr: DashboardMergeRequest): boolean {
  return mr.pipeline === null || mr.pipeline.status === 'success';
}

function stopped(mr: DashboardMergeRequest): boolean {
  return pipelineFailed(mr) || mr.changesRequestedBy.length > 0;
}

function readyToMerge(mr: DashboardMergeRequest, mine: boolean): boolean {
  return mr.mergeable && mr.canMerge && pipelineOver(mr) && !stopped(mr) && (mine || mr.approvedBy.length > 0);
}

function steps(mr: DashboardMergeRequest, action: 'merge' | 'review' | 'fix'): TodoStep[] {
  const refused = mr.changesRequestedBy.length > 0;
  const result: TodoStep[] = [];
  if (mr.pipeline) {
    result.push({ state: pipelineFailed(mr) ? 'failed' : pipelineOver(mr) ? 'done' : 'todo', label: t('home.steps.pipeline') });
  }
  if (action !== 'merge' || mr.approvedBy.length > 0) {
    result.push({ state: refused ? 'failed' : action === 'review' ? 'here' : mr.approvedBy.length > 0 ? 'done' : 'todo', label: t('home.steps.review') });
  }
  result.push({ state: action === 'merge' ? 'here' : 'todo', label: t('home.steps.merge') });
  return result;
}

function reasonToStop(mr: DashboardMergeRequest): string {
  const refused = mr.changesRequestedBy;
  return refused.length > 0 ? tn('home.reason.changesRequested', refused.length, { names: names(refused) }) : t('home.reason.pipelineFailed');
}

function mergeRequestTodo(mr: DashboardMergeRequest, mine: boolean): Todo | null {
  const action = readyToMerge(mr, mine) ? 'merge' : mine ? (stopped(mr) ? 'fix' : null) : stopped(mr) ? null : 'review';
  if (!action) {
    return null;
  }
  const repository = pathOf(mr.repository);
  const author = mr.author?.username ?? null;
  const reason =
    action === 'fix'
      ? reasonToStop(mr)
      : action === 'review'
        ? t(author ? 'home.reason.review' : 'home.reason.reviewUnknown', { name: author })
        : mr.approvedBy.length > 0
          ? tn('home.reason.approved', mr.approvedBy.length, { names: names(mr.approvedBy) })
          : t('home.reason.ready');
  return {
    key: `mr-${mr.id}`,
    action,
    mergeRequest: mr,
    title: mr.title,
    person: author,
    icon: 'git-pull-request',
    where: author && !mine ? t('home.personIn', { name: author, repository }) : repository,
    reason,
    steps: steps(mr, action),
    link: pageOf(mr.repository, 'merge-requests', mr.id),
    changes: mr.changes,
  };
}

function jobTodo(job: WaitingJob): Todo {
  const repository = pathOf(job.repository);
  return {
    key: `job-${job.id}`,
    action: 'launch',
    job,
    title: t('home.launchTitle', { job: job.name, repository: job.repository.name }),
    person: null,
    icon: 'play',
    where: t('home.branchOf', { ref: job.refName, repository }),
    reason: t('home.reason.launch'),
    steps: [
      { state: 'done', label: t('home.steps.pipeline') },
      { state: 'here', label: job.name },
    ],
    link: pageOf(job.repository, 'pipelines', job.pipelineId),
    changes: null,
  };
}

function issueTodo(issue: DashboardIssue): Todo {
  return {
    key: `issue-${issue.id}`,
    action: issue.status === 'todo' ? 'start' : 'continue',
    issue,
    title: issue.title,
    person: null,
    icon: 'circle-dot',
    where: t('home.issueIn', { number: issue.number, repository: pathOf(issue.repository) }),
    reason: t('home.reason.assigned'),
    steps: [],
    link: pageOf(issue.repository, 'issues', String(issue.number)),
    changes: null,
  };
}

/** What only the reader can move, quickest first. */
export function todos(data: DashboardResponse): Todo[] {
  return [
    ...data.authoredMergeRequests.map((mr) => mergeRequestTodo(mr, true)),
    ...data.mergeRequestsToReview.map((mr) => mergeRequestTodo(mr, false)),
    ...data.waitingJobs.map(jobTodo),
    ...data.assignedIssues.map(issueTodo),
  ]
    .filter((todo) => todo !== null)
    .sort((a, b) => ORDER.indexOf(a.action) - ORDER.indexOf(b.action) || (a.action === 'review' ? changedLines(a.changes) - changedLines(b.changes) : 0));
}

/** A list came back full: there may be more than what it holds. */
export function mayHoldMore(data: DashboardResponse): boolean {
  return [data.assignedIssues, data.authoredMergeRequests, data.mergeRequestsToReview, data.waitingJobs].some((list) => list.length >= CAP);
}

function awaitedMergeRequest(mr: DashboardMergeRequest, mine: boolean): Awaited | null {
  if (mergeRequestTodo(mr, mine)) {
    return null;
  }
  const author = mr.author?.username ?? null;
  const reason = !mine
    ? t(mr.changesRequestedBy.length > 0 ? 'home.awaited.authorChanges' : 'home.awaited.authorPipeline', { name: author ?? t('home.someone') })
    : !pipelineOver(mr)
      ? t('home.awaited.pipeline')
      : mr.mergeable && mr.approvedBy.length > 0
        ? t('home.awaited.maintainer')
        : t('home.awaited.review');
  return { key: mr.id, title: mr.title, person: mine ? null : author, icon: 'git-pull-request', reason, link: pageOf(mr.repository, 'merge-requests', mr.id) };
}

function awaitedIssue(issue: DashboardIssue): Awaited {
  const person = issue.assignee?.username ?? null;
  return {
    key: issue.id,
    title: issue.title,
    person,
    icon: 'circle-dot',
    reason: person ? t('home.awaited.assignee', { name: person }) : t('home.awaited.nobody'),
    link: pageOf(issue.repository, 'issues', String(issue.number)),
  };
}

/** What the reader opened or reviews, and which someone else has to move. */
export function awaited(data: DashboardResponse): Awaited[] {
  const assigned = new Set(data.assignedIssues.map((issue) => issue.id));
  return [
    ...data.authoredMergeRequests.map((mr) => awaitedMergeRequest(mr, true)),
    ...data.mergeRequestsToReview.map((mr) => awaitedMergeRequest(mr, false)),
    ...data.authoredIssues.filter((issue) => !assigned.has(issue.id)).map(awaitedIssue),
  ].filter((item) => item !== null);
}
