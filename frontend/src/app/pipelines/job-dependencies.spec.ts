import { blockersOf, directDependencies, longestChain } from './job-dependencies';
import { JobSummary } from './pipelines.service';
import { at, makeJob } from './pipeline-story-fixtures';

const job = (name: string, stage: string, overrides: Partial<JobSummary> = {}) => makeJob({ id: name, name, stage, status: 'success', ...overrides });
const names = (jobs: JobSummary[] | undefined) => jobs?.map(({ name }) => name);

describe('directDependencies', () => {
  it('makes a job without needs wait for the stages before, less those the others already wait for', () => {
    const dependencies = directDependencies([job('compile', 'build'), job('unit', 'test'), job('lint', 'test'), job('deploy', 'publish')]);

    expect(names(dependencies.get('compile'))).toEqual([]);
    expect(names(dependencies.get('unit'))).toEqual(['compile']);
    expect(names(dependencies.get('deploy'))).toEqual(['unit', 'lint']);
  });

  it('keeps to the needs of a job that has some, less those one of them implies', () => {
    const dependencies = directDependencies([job('compile', 'build'), job('site', 'build'), job('unit', 'test', { needs: ['compile'] }), job('deploy', 'publish', { needs: ['compile', 'unit', 'site'] })]);

    expect(names(dependencies.get('unit'))).toEqual(['compile']);
    expect(names(dependencies.get('deploy'))).toEqual(['unit', 'site']);
  });
});

describe('longestChain', () => {
  it('goes back from the job that finished last through what it waited for longest', () => {
    const jobs = [
      job('compile', 'build', { startedAt: at(0), finishedAt: at(80) }),
      job('site', 'build', { startedAt: at(0), finishedAt: at(50) }),
      job('unit', 'test', { startedAt: at(81), finishedAt: at(200) }),
      job('lint', 'test', { startedAt: at(81), finishedAt: at(100) }),
    ];

    expect(names(longestChain(jobs, directDependencies(jobs)))).toEqual(['compile', 'unit']);
    expect(longestChain([job('a', 'build')], new Map())).toEqual([]);
  });
});

describe('blockersOf', () => {
  it('finds the jobs that failed behind skipped ones', () => {
    const jobs = [job('unit', 'test', { status: 'failed' }), job('image', 'package', { status: 'skipped' }), job('deploy', 'publish', { status: 'skipped' })];

    expect(names(blockersOf(jobs[2], directDependencies(jobs)))).toEqual(['unit']);
  });
});
