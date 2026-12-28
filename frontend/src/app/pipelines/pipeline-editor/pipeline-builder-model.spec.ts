import {
  BuilderJob,
  BuilderState,
  NEW_PIPELINE,
  insertJob,
  addStage,
  duplicateJob,
  fromDefinition,
  jobsOf,
  moveJob,
  moveStage,
  possibleNeeds,
  possibleWaiters,
  removeJob,
  removeStage,
  renameStage,
  toDefinition,
  uniqueName,
  updateJob,
} from './pipeline-builder-model';
import { DefinitionDto } from './pipeline-definitions.service';

const job = (name: string, stage: string, extra: Partial<BuilderJob> = {}): BuilderJob => ({
  name,
  stage,
  image: 'rust:1',
  script: ['cargo build'],
  variables: [],
  needs: [],
  tags: [],
  cache: [],
  ...extra,
});

const state = (stages: string[], jobs: BuilderJob[]): BuilderState => ({ stages, jobs });
const names = (jobs: BuilderJob[]) => jobs.map((j) => j.name);

describe('pipeline builder model', () => {
  describe('conversion', () => {
    const definition: DefinitionDto = {
      stages: ['build', 'test'],
      jobs: {
        unit: { stage: 'test', image: 'rust:1', script: ['cargo test'], variables: { RUST_LOG: 'debug' }, needs: ['compile'], tags: ['docker'], cache: ['cargo'] },
        compile: { stage: 'build', image: 'rust:1', script: ['cargo build'], variables: {}, needs: [], tags: [], cache: [] },
      },
    };

    it('groups the jobs by stage in the order of the stages', () => {
      const result = fromDefinition(definition);

      expect(result.stages).toEqual(['build', 'test']);
      expect(names(result.jobs)).toEqual(['compile', 'unit']);
    });

    it('turns variables into rows and back', () => {
      const result = fromDefinition(definition);

      expect(result.jobs[1].variables).toEqual([{ key: 'RUST_LOG', value: 'debug' }]);
      expect(toDefinition(result)).toEqual(definition);
    });

    it('drops a variable row with no key instead of writing an empty name', () => {
      const withBlankRow = state(['a'], [job('x', 'a', { variables: [{ key: ' ', value: 'v' }, { key: 'K', value: 'w' }] })]);

      expect(toDefinition(withBlankRow).jobs['x'].variables).toEqual({ K: 'w' });
    });

    it('does not write blank command lines', () => {
      const withBlanks = state(['a'], [job('x', 'a', { script: ['npm ci', '', '  ', 'npm test'] })]);

      expect(toDefinition(withBlanks).jobs['x'].script).toEqual(['npm ci', 'npm test']);
    });

    it('does not share arrays with its input', () => {
      const result = fromDefinition(definition);
      result.jobs[0].script.push('extra');

      expect(definition.jobs['compile'].script).toEqual(['cargo build']);
    });

    it('carries the rules of a job there and back, and adds none to a job without', () => {
      const rules = { branches: ['main'], mergeRequests: true, changes: ['src/**'] };
      const withRules: DefinitionDto = { ...definition, jobs: { ...definition.jobs, unit: { ...definition.jobs['unit'], rules } } };

      const back = toDefinition(fromDefinition(withRules));

      expect(back.jobs['unit'].rules).toEqual(rules);
      expect('rules' in back.jobs['compile']).toBe(false);
    });

    it('carries the artifacts of a job there and back, to a copy of it too, and adds none to a job without', () => {
      const artifacts = { paths: ['dist/', 'reports/*.xml'], expire_in: '1 week', when: 'always' as const };
      const withArtifacts: DefinitionDto = { ...definition, jobs: { ...definition.jobs, unit: { ...definition.jobs['unit'], artifacts } } };

      const state = fromDefinition(withArtifacts);
      const back = toDefinition(state);
      const copied = duplicateJob(state, 'unit')!;

      expect(back.jobs['unit'].artifacts).toEqual(artifacts);
      expect('artifacts' in back.jobs['compile']).toBe(false);
      expect(copied.state.jobs.find((job) => job.name === 'unit-2')!.artifacts).toEqual(artifacts);
      expect(copied.state.jobs.find((job) => job.name === 'unit-2')!.artifacts).not.toBe(state.jobs.find((job) => job.name === 'unit')!.artifacts);
    });

    it("keeps a workflow's name, on and inputs, and a job that calls a workflow, there and back", () => {
      const definition: DefinitionDto = {
        name: 'Release',
        on: ['manual'],
        inputs: { version: { required: true }, dry_run: { type: 'boolean', default: false } },
        stages: ['test', 'build'],
        jobs: {
          tests: { stage: 'test', image: '', script: [], variables: {}, needs: [], tags: [], cache: [], workflow: 'tests', with: { SUITE: 'full' }, secrets: ['TOKEN'] },
          build: { stage: 'build', image: 'alpine', script: ['make'], variables: {}, needs: [], tags: [], cache: [] },
        },
      };

      const back = toDefinition(fromDefinition(definition));

      expect(back.name).toBe('Release');
      expect(back.on).toEqual(['manual']);
      expect(back.inputs).toEqual(definition.inputs);
      expect(back.jobs['tests']).toEqual(expect.objectContaining({ workflow: 'tests', with: { SUITE: 'full' }, secrets: ['TOKEN'] }));
      expect(back.jobs['build'].workflow).toBeUndefined();
    });

    it('does not share the rules with its input, and a copy of a job gets its own', () => {
      const rules = { branches: ['main'] };
      const state = fromDefinition({ ...definition, jobs: { unit: { ...definition.jobs['unit'], rules } } });

      const copied = duplicateJob(state, 'unit')!;

      expect(state.jobs[0].rules).not.toBe(rules);
      expect(copied.state.jobs[1].rules).toEqual(rules);
      expect(copied.state.jobs[1].rules).not.toBe(state.jobs[0].rules);
    });
  });

  describe('stages', () => {
    it('adds a trimmed stage once and ignores an empty or repeated one', () => {
      let result = addStage(NEW_PIPELINE, ' deploy ');
      expect(result.stages).toEqual(['build', 'test', 'deploy']);

      result = addStage(result, 'deploy');
      result = addStage(result, '   ');
      expect(result.stages).toEqual(['build', 'test', 'deploy']);
    });

    it('renames a stage and its jobs follow', () => {
      const start = state(['build', 'test'], [job('compile', 'build'), job('unit', 'test')]);

      const result = renameStage(start, 'build', 'compile-all');

      expect(result.stages).toEqual(['compile-all', 'test']);
      expect(jobsOf(result, 'compile-all').map((j) => j.name)).toEqual(['compile']);
    });

    it('refuses a rename to an empty name or to another stage', () => {
      const start = state(['build', 'test'], [job('compile', 'build')]);

      expect(renameStage(start, 'build', '')).toBe(start);
      expect(renameStage(start, 'build', 'test')).toBe(start);
      expect(renameStage(start, 'nowhere', 'x')).toBe(start);
    });

    it('removes an empty stage and keeps one that still has jobs', () => {
      const start = state(['build', 'test', 'empty'], [job('compile', 'build')]);

      expect(removeStage(start, 'empty').stages).toEqual(['build', 'test']);
      expect(removeStage(start, 'build')).toBe(start);
    });

    it('moves a stage in the order, its jobs staying in it', () => {
      const start = state(['build', 'test', 'deploy'], [job('compile', 'build'), job('unit', 'test'), job('ship', 'deploy')]);

      const result = moveStage(start, 2, 0);

      expect(result.stages).toEqual(['deploy', 'build', 'test']);
      expect(names(result.jobs)).toEqual(['ship', 'compile', 'unit']);
      expect(moveStage(start, 1, 1)).toBe(start);
      expect(moveStage(start, 0, 9)).toBe(start);
    });
  });

  describe('jobs', () => {
    it('takes the first free name, and puts a new job at the end of its stage', () => {
      expect(uniqueName(['a'], 'b')).toBe('b');
      expect(uniqueName(['a', 'a-2'], 'a')).toBe('a-3');

      const result = insertJob(state(['build', 'test'], [job('compile', 'build'), job('unit', 'test')]), job('lint', 'build'));

      expect(names(result.jobs)).toEqual(['compile', 'lint', 'unit']);
    });

    it('renames a job and the jobs that wait for it follow', () => {
      const start = state(['build', 'test'], [job('compile', 'build'), job('unit', 'test', { needs: ['compile'] })]);

      const result = updateJob(start, 'compile', { name: ' build-all ' });

      expect(names(result.jobs)).toEqual(['build-all', 'unit']);
      expect(result.jobs[1].needs).toEqual(['build-all']);
    });

    it('keeps the old name when the new one is empty or taken', () => {
      const start = state(['build'], [job('a', 'build'), job('b', 'build')]);

      expect(updateJob(start, 'a', { name: '' }).jobs[0].name).toBe('a');
      expect(updateJob(start, 'a', { name: 'b' }).jobs[0].name).toBe('a');
      expect(updateJob(start, 'a', { name: 'b', image: 'node:22' }).jobs[0].image).toBe('node:22');
    });

    it('changes the other fields without renaming', () => {
      const start = state(['build'], [job('a', 'build')]);

      const result = updateJob(start, 'a', { image: 'node:22', script: ['npm ci', 'npm test'] });

      expect(result.jobs[0]).toMatchObject({ name: 'a', image: 'node:22', script: ['npm ci', 'npm test'] });
    });

    it('removes a job and every needs that named it', () => {
      const start = state(['build', 'test'], [job('compile', 'build'), job('unit', 'test', { needs: ['compile'] })]);

      const result = removeJob(start, 'compile');

      expect(names(result.jobs)).toEqual(['unit']);
      expect(result.jobs[0].needs).toEqual([]);
    });

    it('ignores a change to a job that does not exist', () => {
      const start = state(['build'], [job('a', 'build')]);

      expect(updateJob(start, 'ghost', { image: 'x' })).toBe(start);
    });
  });

  describe('duplicating a job', () => {
    it('puts a copy right after it, under a free name, waiting for what it waits for', () => {
      const state: BuilderState = { stages: ['build', 'test'], jobs: [job('compile', 'build'), job('unit', 'test', { needs: ['compile'], variables: [{ key: 'A', value: '1' }] }), job('lint', 'test')] };

      const result = duplicateJob(state, 'unit')!;

      expect(result.copy).toBe('unit-2');
      expect(result.state.jobs.map((j) => j.name)).toEqual(['compile', 'unit', 'unit-2', 'lint']);
      expect(result.state.jobs[2]).toMatchObject({ stage: 'test', needs: ['compile'], variables: [{ key: 'A', value: '1' }] });
    });

    it('shares nothing with the original: changing the copy leaves it as it was', () => {
      const state: BuilderState = { stages: ['build'], jobs: [job('compile', 'build')] };
      const { state: next } = duplicateJob(state, 'compile')!;

      next.jobs[1].script.push('cargo doc');

      expect(next.jobs[0].script).toEqual(['cargo build']);
    });

    it('takes the next free number when the obvious name is used', () => {
      const state: BuilderState = { stages: ['build'], jobs: [job('compile', 'build'), job('compile-2', 'build')] };

      expect(duplicateJob(state, 'compile')!.copy).toBe('compile-3');
      expect(duplicateJob(state, 'missing')).toBeNull();
    });
  });

  describe('moving a job', () => {
    const start = state(['build', 'test'], [job('a', 'build'), job('b', 'build'), job('c', 'test')]);

    it('reorders inside a stage', () => {
      expect(names(jobsOf(moveJob(start, 'a', 'build', 1), 'build'))).toEqual(['b', 'a']);
      expect(names(jobsOf(moveJob(start, 'b', 'build', 0), 'build'))).toEqual(['b', 'a']);
    });

    it('moves to another stage at the given place', () => {
      const result = moveJob(start, 'a', 'test', 0);

      expect(names(jobsOf(result, 'build'))).toEqual(['b']);
      expect(names(jobsOf(result, 'test'))).toEqual(['a', 'c']);
      expect(result.jobs.find((j) => j.name === 'a')?.stage).toBe('test');
    });

    it('puts a job at the end when the place is past the end, and at the start when before it', () => {
      expect(names(jobsOf(moveJob(start, 'a', 'test', 99), 'test'))).toEqual(['c', 'a']);
      expect(names(jobsOf(moveJob(start, 'c', 'build', -4), 'build'))).toEqual(['c', 'a', 'b']);
    });

    it('moves into an empty stage', () => {
      const withEmpty = state(['build', 'test', 'deploy'], start.jobs);

      expect(names(jobsOf(moveJob(withEmpty, 'c', 'deploy', 0), 'deploy'))).toEqual(['c']);
    });

    it('leaves the dependencies alone, even when the job now comes before what it waits for', () => {
      const dependent = state(['build', 'test'], [job('a', 'build'), job('b', 'test', { needs: ['a'] })]);

      const result = moveJob(dependent, 'b', 'build', 0);

      expect(result.jobs.find((j) => j.name === 'b')?.needs).toEqual(['a']);
    });

    it('ignores an unknown job or stage', () => {
      expect(moveJob(start, 'ghost', 'build', 0)).toBe(start);
      expect(moveJob(start, 'a', 'nowhere', 0)).toBe(start);
    });
  });

  describe('possible dependencies', () => {
    it('offers the other jobs of its own stage and the earlier ones', () => {
      const s = state(['build', 'test', 'deploy'], [job('a', 'build'), job('b', 'build'), job('c', 'test'), job('d', 'deploy')]);

      expect(possibleNeeds(s, 'c')).toEqual(['a', 'b']);
      expect(possibleNeeds(s, 'a')).toEqual(['b']);
      expect(possibleNeeds(s, 'ghost')).toEqual([]);
    });
  });

  describe('jobs that may wait for another', () => {
    const waiting = (name: string, stage: string, needs: string[]) => ({ ...job(name, stage), needs });

    it('are those of its stage and the later ones, except those already waiting', () => {
      const s = state(['build', 'test'], [job('a', 'build'), job('b', 'build'), waiting('c', 'test', ['a']), job('d', 'test')]);

      expect(possibleWaiters(s, 'a')).toEqual(['b', 'd']);
      expect(possibleWaiters(s, 'd')).toEqual(['c']);
    });

    it('never close a circle, even through other jobs', () => {
      const s = state(['test'], [job('a', 'test'), waiting('b', 'test', ['a']), waiting('c', 'test', ['b'])]);

      expect(possibleWaiters(s, 'c')).toEqual([]);
    });

    it('survive a file whose jobs already wait for each other', () => {
      const s = state(['test'], [waiting('a', 'test', ['b']), waiting('b', 'test', ['a'])]);

      expect(possibleWaiters(s, 'a')).toEqual([]);
    });
  });
});
