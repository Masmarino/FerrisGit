import { failureOrigin, remainingTime } from './pipeline-past';
import { PipelineSummary } from './pipelines.service';

const START = Date.parse('2026-01-01T00:00:00Z');
const pipeline = (minute: number, status: PipelineSummary['status'], overrides: Partial<PipelineSummary> = {}): PipelineSummary => ({
  id: `p${minute}`,
  commitSha: `sha${minute}`,
  branch: 'theme',
  status,
  createdAt: new Date(START + minute * 60_000).toISOString(),
  finishedAt: status === 'running' ? null : new Date(START + minute * 60_000 + 100_000).toISOString(),
  triggeredBy: null,
  commitMessage: null,
  error: null,
  ...overrides,
});

describe('failureOrigin', () => {
  const failed = pipeline(10, 'failed');

  it('finds the first failure since the branch last passed', () => {
    const origin = failureOrigin(failed, [failed, pipeline(8, 'failed'), pipeline(7, 'canceled'), pipeline(5, 'success'), pipeline(3, 'failed')], 'main');
    expect(origin).toMatchObject({ kind: 'since', first: { id: 'p8' } });
  });

  it('says when the same commit passed before', () => {
    expect(failureOrigin(failed, [failed, pipeline(5, 'success', { commitSha: 'sha10' })], 'main')?.kind).toBe('same-commit');
  });

  it('compares with the default branch when the branch never passed', () => {
    const main = (status: PipelineSummary['status']) => pipeline(2, status, { branch: 'main' });
    expect(failureOrigin(failed, [failed, main('success')], 'main')?.kind).toBe('branch');
    expect(failureOrigin(failed, [failed, main('failed')], 'main')?.kind).toBe('default-too');
  });

  it('says nothing without anything to compare with, another workflow included', () => {
    const nightly = pipeline(5, 'success', { workflow: { key: 'nightly', name: null } });
    expect(failureOrigin(failed, [failed, nightly], 'main')).toBeNull();
    expect(failureOrigin({ ...failed, branch: null }, [failed], 'main')).toBeNull();
  });
});

describe('remainingTime', () => {
  const running = pipeline(20, 'running');
  const past = [running, pipeline(9, 'success'), pipeline(8, 'success'), pipeline(7, 'failed')];

  it('is what usually remains, and unknown once over time or without a success', () => {
    const after = (seconds: number) => Date.parse(running.createdAt) + seconds * 1000;
    expect(remainingTime(running, past, after(40))).toBe(60_000);
    expect(remainingTime(running, past, after(140))).toBeNull();
    expect(remainingTime(running, [running], after(40))).toBeNull();
  });
});
