import { JobSummary } from './pipelines.service';
import { groupByStage } from './pipeline-helpers';

/**
 * The jobs each job waits for, by id. A job without `needs` waits for every job of the stages before its own; those
 * that another one already waits for are left out, as they say nothing more.
 */
export function directDependencies(jobs: JobSummary[]): Map<string, JobSummary[]> {
  const byName = new Map(jobs.map((job) => [job.name, job]));
  const declared = new Map<string, JobSummary[]>();
  const before: JobSummary[] = [];
  for (const { jobs: stageJobs } of groupByStage(jobs)) {
    for (const job of stageJobs) {
      declared.set(job.id, job.needs.length > 0 ? job.needs.flatMap((name) => byName.get(name) ?? []) : [...before]);
    }
    before.push(...stageJobs);
  }

  const ancestors = new Map<string, Set<string>>();
  const ancestorsOf = (id: string): Set<string> => {
    const known = ancestors.get(id);
    if (known) {
      return known;
    }
    const found = new Set<string>();
    ancestors.set(id, found);
    for (const job of declared.get(id) ?? []) {
      found.add(job.id);
      ancestorsOf(job.id).forEach((ancestor) => found.add(ancestor));
    }
    return found;
  };
  return new Map([...declared].map(([id, needs]) => [id, needs.filter((need) => !needs.some((other) => other.id !== need.id && ancestorsOf(other.id).has(need.id)))]));
}

/**
 * The jobs that made the pipeline last: from the one that finished last, back through the one each waited for longest.
 * First job first.
 */
export function longestChain(jobs: JobSummary[], dependencies: Map<string, JobSummary[]>): JobSummary[] {
  const last = (candidates: JobSummary[]) =>
    candidates.filter((job) => job.startedAt && job.finishedAt).reduce<JobSummary | null>((latest, job) => (latest && Date.parse(latest.finishedAt!) >= Date.parse(job.finishedAt!) ? latest : job), null);
  const chain: JobSummary[] = [];
  for (let job = last(jobs); job && !chain.includes(job); job = last(dependencies.get(job.id) ?? [])) {
    chain.unshift(job);
  }
  return chain;
}

/** What keeps a skipped job from running: the jobs that didn't succeed, however far before it. */
export function blockersOf(job: JobSummary, dependencies: Map<string, JobSummary[]>): JobSummary[] {
  const blockers = new Set<JobSummary>();
  const visit = (current: JobSummary) => {
    for (const need of dependencies.get(current.id) ?? []) {
      if (need.status === 'skipped') {
        visit(need);
      } else if (need.status === 'failed' || need.status === 'canceled') {
        blockers.add(need);
      }
    }
  };
  visit(job);
  return [...blockers];
}
