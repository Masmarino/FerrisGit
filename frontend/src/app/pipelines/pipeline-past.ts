import { PipelineSummary } from './pipelines.service';

/**
 * Since when a pipeline fails:
 * - `since`: its branch passed before `first`;
 * - `same-commit`: the very same commit passed before;
 * - `branch`: its branch never passed, while the default one does;
 * - `default-too`: the default branch fails as well.
 */
export interface FailureOrigin {
  kind: 'since' | 'same-commit' | 'branch' | 'default-too';
  /** The first pipeline of its branch to fail, without a success since. */
  first: PipelineSummary;
}

/** How many successes an estimate is made from. */
const SAMPLE = 5;

const sameFile = (a: PipelineSummary, b: PipelineSummary) => (a.workflow?.key ?? null) === (b.workflow?.key ?? null);

/** The pipelines that ran the same file on `branch` before this one and got a result, latest first. */
function resultsBefore(pipeline: PipelineSummary, all: PipelineSummary[], branch: string): PipelineSummary[] {
  const start = Date.parse(pipeline.createdAt);
  return all
    .filter((other) => other.id !== pipeline.id && other.branch === branch && sameFile(other, pipeline) && Date.parse(other.createdAt) < start && (other.status === 'success' || other.status === 'failed'))
    .sort((a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt));
}

/** `null` when the past says nothing: no branch, or nothing to compare with. */
export function failureOrigin(pipeline: PipelineSummary, all: PipelineSummary[], defaultBranch: string | null): FailureOrigin | null {
  if (!pipeline.branch) {
    return null;
  }
  let first = pipeline;
  for (const previous of resultsBefore(pipeline, all, pipeline.branch)) {
    if (previous.status === 'success') {
      return { kind: previous.commitSha === first.commitSha ? 'same-commit' : 'since', first };
    }
    first = previous;
  }
  if (!defaultBranch || defaultBranch === pipeline.branch) {
    return null;
  }
  const reference = resultsBefore(pipeline, all, defaultBranch)[0];
  return reference ? { kind: reference.status === 'success' ? 'branch' : 'default-too', first } : null;
}

/** How long a running pipeline still has, from its latest successes. `null` when unknown, or when it is over time. */
export function remainingTime(pipeline: PipelineSummary, all: PipelineSummary[], now: number): number | null {
  const durations = all
    .filter((other) => other.status === 'success' && other.finishedAt !== null && sameFile(other, pipeline))
    .slice(0, SAMPLE)
    .map((other) => Date.parse(other.finishedAt!) - Date.parse(other.createdAt))
    .sort((a, b) => a - b);
  if (durations.length === 0) {
    return null;
  }
  const remaining = durations[Math.floor(durations.length / 2)] - (now - Date.parse(pipeline.createdAt));
  return remaining > 0 ? remaining : null;
}
