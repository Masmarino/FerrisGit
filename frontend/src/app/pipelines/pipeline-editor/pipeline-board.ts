import { BuilderJob, BuilderState, commandsOf, jobsOf } from './pipeline-builder-model';
import { PipelineLink } from './pipeline-links';
import { t } from '../../shared/i18n/translator';

/**
 * What the board shows of a pipeline: a column per stage, a card per job, and the links between them. Pure functions,
 * so that what a card says only depends on the pipeline.
 */

export const stageId = (index: number) => `pipeline-stage-${index}`;

export interface CardView {
  job: BuilderJob;
  /** What the server says is wrong with this job (warnings are not counted). */
  problemCount: number;
  menuLabel: string;
  moveTargets: string[];
  /** What the job is for: its last command. The ones before only set it up (`cd web`, `npm ci`). */
  mainCommand: string | null;
  /** How many commands come before the main one. */
  setupCommands: number;
  /** When it runs, for a job that doesn't run in every pipeline. */
  conditions: string;
  /** Whether links arrive on its left, and leave from its right. */
  hasLinksIn: boolean;
  hasLinksOut: boolean;
  /** Its link to the pointed job: a job the pointed one waits for, or one that waits for it. */
  relation: 'waited' | 'waiting' | null;
}

export interface LaneView {
  stage: string;
  index: number;
  id: string;
  headingId: string;
  cards: CardView[];
  canMoveBefore: boolean;
  canMoveAfter: boolean;
  /** Only an empty stage can be removed: deleting its jobs with it is not something a single click should do. */
  removable: boolean;
}

/** The link between `job` and the pointed job, seen from `job`. */
function relationTo(pointed: BuilderJob | null, job: BuilderJob): CardView['relation'] {
  if (!pointed || pointed.name === job.name) {
    return null;
  }
  return pointed.needs.includes(job.name) ? 'waited' : job.needs.includes(pointed.name) ? 'waiting' : null;
}

/** When a job runs, in a few words. Nothing for one that runs in every pipeline. */
export function conditionsOf(job: BuilderJob): string[] {
  const { branches = [], tags = [], changes = [], mergeRequests, schedules, manual } = job.rules ?? {};
  return [
    ...(branches.length > 0 ? [t('pipelines.editor.when.branches', { names: branches.join(', ') })] : []),
    ...(tags.length > 0 ? [t('pipelines.editor.when.tags', { names: tags.join(', ') })] : []),
    ...(mergeRequests ? [t('pipelines.editor.when.mergeRequests')] : []),
    ...(schedules ? [t('pipelines.editor.when.schedules')] : []),
    ...(changes.length > 0 ? [t('pipelines.editor.when.changes')] : []),
    ...(manual ? [t('pipelines.editor.when.manual')] : []),
  ];
}

/**
 * The columns of the board. `problemJobs` names the job of each problem the server reports (one entry per problem), and
 * `pointed` is the job under the pointer or with the focus.
 */
export function boardLanes(state: BuilderState, problemJobs: readonly (string | null | undefined)[], pointed: string | null): LaneView[] {
  const pointedJob = state.jobs.find((job) => job.name === pointed) ?? null;
  const counts = new Map<string, number>();
  for (const job of problemJobs) {
    if (job) {
      counts.set(job, (counts.get(job) ?? 0) + 1);
    }
  }
  return state.stages.map((stage, index) => {
    const jobs = jobsOf(state, stage);
    return {
      stage,
      index,
      id: stageId(index),
      headingId: `${stageId(index)}-title`,
      cards: jobs.map((job) => {
        const commands = commandsOf(job);
        return {
          job,
          problemCount: counts.get(job.name) ?? 0,
          menuLabel: t('pipelines.editor.jobActions', { name: job.name }),
          moveTargets: state.stages.filter((other) => other !== stage),
          mainCommand: commands.at(-1) ?? null,
          setupCommands: Math.max(0, commands.length - 1),
          conditions: conditionsOf(job).join(', '),
          hasLinksIn: job.needs.some((need) => state.jobs.some((other) => other.name === need)),
          hasLinksOut: state.jobs.some((other) => other.needs.includes(job.name)),
          relation: relationTo(pointedJob, job),
        };
      }),
      canMoveBefore: index > 0,
      canMoveAfter: index < state.stages.length - 1,
      removable: jobs.length === 0,
    };
  });
}

/**
 * Every `needs` of the board, as on a pipeline's page. A need on a job that does not exist draws nothing. A need on a
 * job of a later stage is drawn as refused, since the server refuses it (check_pipeline_definition). The same stage is
 * allowed.
 */
export function boardLinks(state: BuilderState, pointed: string | null): PipelineLink[] {
  const rank = new Map(state.jobs.map((job) => [job.name, state.stages.indexOf(job.stage)]));
  return state.jobs.flatMap((job) =>
    job.needs
      .filter((need) => rank.has(need))
      .map((need) => ({ from: need, to: job.name, highlighted: pointed === need || pointed === job.name, invalid: rank.get(need)! > rank.get(job.name)! })),
  );
}
