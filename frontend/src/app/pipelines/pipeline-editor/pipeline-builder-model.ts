import { DefinitionDto, JobDto, JobRulesDto } from './pipeline-definitions.service';

/**
 * A variable as an editable row. Rows rather than a map, so that an empty or repeated key can be typed before it is
 * valid.
 */
export interface BuilderVariable {
  key: string;
  value: string;
}

export interface BuilderJob {
  name: string;
  stage: string;
  image: string;
  script: string[];
  variables: BuilderVariable[];
  needs: string[];
  tags: string[];
  cache: string[];
  /** What the job keeps, which the editor doesn't change but must not lose. */
  artifacts?: JobDto['artifacts'];
  /** Absent for a job that runs in every pipeline, the same as in the file. */
  rules?: JobRulesDto;
  /** Set on a job that calls a workflow, which the editor keeps as it is. */
  call?: Pick<JobDto, 'workflow' | 'with' | 'secrets'>;
}

/** What the editor edits: the stages in order, and the jobs, which keep their order within a stage. */
export interface BuilderState {
  stages: string[];
  jobs: BuilderJob[];
  /** The file's `name`, `on` and `inputs`, which the editor doesn't change but must not lose. */
  header?: Pick<DefinitionDto, 'name' | 'on' | 'inputs'>;
}

export const NEW_PIPELINE: BuilderState = { stages: ['build', 'test'], jobs: [] };

export const jobsOf = (state: BuilderState, stage: string): BuilderJob[] => state.jobs.filter((job) => job.stage === stage);

/**
 * The jobs grouped by stage, in the order of `stages`, with those of an unknown stage last. Within a stage they keep
 * their order.
 */
function grouped(stages: string[], jobs: BuilderJob[]): BuilderJob[] {
  const known = stages.flatMap((stage) => jobs.filter((job) => job.stage === stage));
  return [...known, ...jobs.filter((job) => !stages.includes(job.stage))];
}

export function fromDefinition(definition: DefinitionDto): BuilderState {
  const jobs: BuilderJob[] = Object.entries(definition.jobs).map(([name, job]) => ({
    name,
    stage: job.stage,
    image: job.image,
    script: [...job.script],
    variables: Object.entries(job.variables).map(([key, value]) => ({ key, value })),
    needs: [...job.needs],
    tags: [...job.tags],
    cache: [...job.cache],
    ...(job.artifacts ? { artifacts: structuredClone(job.artifacts) } : {}),
    ...(job.rules ? { rules: structuredClone(job.rules) } : {}),
    ...(job.workflow ? { call: structuredClone({ workflow: job.workflow, with: job.with, secrets: job.secrets }) } : {}),
  }));
  const { name, on, inputs } = definition;
  const header = name !== undefined || on !== undefined || inputs !== undefined ? { header: structuredClone({ name, on, inputs }) } : {};
  return { stages: [...definition.stages], jobs: grouped(definition.stages, jobs), ...header };
}

export function toDefinition(state: BuilderState): DefinitionDto {
  const jobs: Record<string, JobDto> = {};
  for (const job of state.jobs) {
    jobs[job.name] = {
      stage: job.stage,
      image: job.image,
      // Blank lines are kept while editing (the cursor needs somewhere to go), but never written.
      script: job.script.filter((line) => line.trim() !== ''),
      // A row without a key means nothing: it is dropped rather than written with an empty name.
      variables: Object.fromEntries(job.variables.filter((row) => row.key.trim() !== '').map((row) => [row.key.trim(), row.value])),
      needs: [...job.needs],
      tags: [...job.tags],
      cache: [...job.cache],
      ...(job.artifacts ? { artifacts: structuredClone(job.artifacts) } : {}),
      ...(job.rules ? { rules: structuredClone(job.rules) } : {}),
      ...(job.call ? structuredClone(job.call) : {}),
    };
  }
  return { ...(state.header ? structuredClone(state.header) : {}), stages: [...state.stages], jobs };
}

/** The commands a job runs, without blank lines (those are kept while editing, never written). */
export const commandsOf = (job: BuilderJob): string[] => job.script.map((line) => line.trim()).filter((line) => line !== '');

/** What a job is for: its last command. The ones before only set it up (`cd web`, `npm ci`). */
export const mainCommand = (job: BuilderJob): string | null => commandsOf(job).at(-1) ?? null;

/** `base`, or else `base-2`, `base-3`... the first one no other name uses. */
export function uniqueName(taken: string[], base: string): string {
  if (!taken.includes(base)) {
    return base;
  }
  let n = 2;
  while (taken.includes(`${base}-${n}`)) {
    n++;
  }
  return `${base}-${n}`;
}

export function addStage(state: BuilderState, name: string): BuilderState {
  const trimmed = name.trim();
  if (trimmed === '' || state.stages.includes(trimmed)) {
    return state;
  }
  return { ...state, stages: [...state.stages, trimmed] };
}

/** The stage's jobs follow its new name. A name that is empty or already taken by another stage changes nothing. */
export function renameStage(state: BuilderState, from: string, to: string): BuilderState {
  const trimmed = to.trim();
  if (trimmed === '' || trimmed === from || !state.stages.includes(from) || state.stages.includes(trimmed)) {
    return state;
  }
  return {
    stages: state.stages.map((stage) => (stage === from ? trimmed : stage)),
    jobs: state.jobs.map((job) => (job.stage === from ? { ...job, stage: trimmed } : job)),
  };
}

/** Only an empty stage can be removed: deleting its jobs with it is not something a single click should do. */
export function removeStage(state: BuilderState, stage: string): BuilderState {
  if (jobsOf(state, stage).length > 0) {
    return state;
  }
  return { ...state, stages: state.stages.filter((candidate) => candidate !== stage) };
}

/** Moves a stage to a new position, its jobs staying in it. */
export function moveStage(state: BuilderState, from: number, to: number): BuilderState {
  if (from === to || from < 0 || to < 0 || from >= state.stages.length || to >= state.stages.length) {
    return state;
  }
  const stages = [...state.stages];
  const [stage] = stages.splice(from, 1);
  stages.splice(to, 0, stage);
  return { stages, jobs: grouped(stages, state.jobs) };
}

/** Adds a finished job at the end of its stage. */
export function insertJob(state: BuilderState, job: BuilderJob): BuilderState {
  return { ...state, jobs: grouped(state.stages, [...state.jobs, job]) };
}

/**
 * Changes a job. The `needs` of the jobs that wait for it follow a new name. A name that is empty or used by another
 * job is ignored.
 */
export function updateJob(state: BuilderState, name: string, patch: Partial<BuilderJob>): BuilderState {
  const current = state.jobs.find((job) => job.name === name);
  if (!current) {
    return state;
  }
  const requested = patch.name?.trim();
  const newName = requested !== undefined && requested !== '' && (requested === name || !state.jobs.some((job) => job.name === requested)) ? requested : name;
  const next: BuilderJob = { ...current, ...patch, name: newName };
  const jobs = state.jobs.map((job) => {
    if (job.name === name) {
      return next;
    }
    return newName !== name && job.needs.includes(name) ? { ...job, needs: job.needs.map((need) => (need === name ? newName : need)) } : job;
  });
  return { ...state, jobs: grouped(state.stages, jobs) };
}

/**
 * Adds a copy of the job right after it, in the same stage, under the first free `<name>-2`, `<name>-3`... The copy
 * waits for what the original waits for, and no other job waits for it.
 */
export function duplicateJob(state: BuilderState, name: string): { state: BuilderState; copy: string } | null {
  const original = state.jobs.find((job) => job.name === name);
  if (!original) {
    return null;
  }
  const copy: BuilderJob = {
    ...original,
    name: uniqueName(state.jobs.map((job) => job.name), name),
    script: [...original.script],
    variables: original.variables.map((row) => ({ ...row })),
    needs: [...original.needs],
    tags: [...original.tags],
    cache: [...original.cache],
    ...(original.artifacts ? { artifacts: structuredClone(original.artifacts) } : {}),
    ...(original.rules ? { rules: structuredClone(original.rules) } : {}),
  };
  const at = state.jobs.indexOf(original) + 1;
  return { state: { ...state, jobs: [...state.jobs.slice(0, at), copy, ...state.jobs.slice(at)] }, copy: copy.name };
}

/** Removes the job, and every `needs` that named it. */
export function removeJob(state: BuilderState, name: string): BuilderState {
  return {
    ...state,
    jobs: state.jobs.filter((job) => job.name !== name).map((job) => (job.needs.includes(name) ? { ...job, needs: job.needs.filter((need) => need !== name) } : job)),
  };
}

/**
 * Drops a job into a stage, at `index` among that stage's jobs. A move never changes `needs`: if it puts a job before
 * one it waits for, the server reports it and the editor shows the problem.
 */
export function moveJob(state: BuilderState, name: string, stage: string, index: number): BuilderState {
  const job = state.jobs.find((candidate) => candidate.name === name);
  if (!job || !state.stages.includes(stage)) {
    return state;
  }
  const others = state.jobs.filter((candidate) => candidate.name !== name);
  const target = others.filter((candidate) => candidate.stage === stage);
  const at = Math.max(0, Math.min(index, target.length));
  const moved = { ...job, stage };
  const before = target[at] ? others.indexOf(target[at]) : others.length;
  const jobs = [...others.slice(0, before), moved, ...others.slice(before)];
  return { ...state, jobs: grouped(state.stages, jobs) };
}

/** The jobs that `name` may wait for: the others in its own stage or an earlier one. */
export function possibleNeeds(state: BuilderState, name: string): string[] {
  const job = state.jobs.find((candidate) => candidate.name === name);
  if (!job) {
    return [];
  }
  const rank = state.stages.indexOf(job.stage);
  return state.jobs
    .filter((other) => other.name !== name && state.stages.indexOf(other.stage) !== -1 && state.stages.indexOf(other.stage) <= rank)
    .map((other) => other.name);
}

/** The jobs that could wait for `name` and don't yet, without two jobs ending up waiting for each other. */
export function possibleWaiters(state: BuilderState, name: string): string[] {
  const before = new Set<string>();
  const visit = (current: string) => {
    for (const need of state.jobs.find((job) => job.name === current)?.needs ?? []) {
      if (!before.has(need)) {
        before.add(need);
        visit(need);
      }
    }
  };
  visit(name);
  return state.jobs.filter((job) => !job.needs.includes(name) && !before.has(job.name) && possibleNeeds(state, job.name).includes(name)).map((job) => job.name);
}
