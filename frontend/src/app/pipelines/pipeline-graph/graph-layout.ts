import { routeLinks, RoutedBox, RoutedLink } from '../link-routing';
import { groupByStage } from '../pipeline-helpers';
import { JobSummary } from '../pipelines.service';

const MIN_CARD_WIDTH = 176;
const MAX_CARD_WIDTH = 232;
const CARD_HEIGHT = 44;
const COLUMN_GAP = 56;
const ROW_GAP = 20;
const TITLE_HEIGHT = 32;

export interface GraphCard extends RoutedBox {
  job: JobSummary;
}

export interface GraphLayout {
  stages: { name: string; left: number }[];
  cards: GraphCard[];
  links: RoutedLink[];
  width: number;
  height: number;
}

/**
 * A column per stage, more when jobs of one stage wait for each other, each job level with what it waits for. The cards
 * share `availableWidth`, as far as they stay readable.
 */
export function layoutJobs(jobs: JobSummary[], dependencies: Map<string, JobSummary[]>, availableWidth: number): GraphLayout {
  const groups = groupByStage(jobs).map((stage) => ({ name: stage.name, levels: levels(stage.jobs, dependencies) }));
  const columnCount = groups.reduce((sum, stage) => sum + stage.levels.length, 0);
  const cardWidth = Math.floor(Math.min(MAX_CARD_WIDTH, Math.max(MIN_CARD_WIDTH, (availableWidth - (columnCount - 1) * COLUMN_GAP) / columnCount)));
  const cards = new Map<string, GraphCard>();
  const stages: GraphLayout['stages'] = [];
  const leftOf = (column: number) => column * (cardWidth + COLUMN_GAP);
  let column = 0;
  let rows = 0;
  for (const stage of groups) {
    stages.push({ name: stage.name, left: leftOf(column) });
    for (const level of stage.levels) {
      const height = (job: JobSummary) => {
        const tops = (dependencies.get(job.id) ?? []).flatMap((need) => cards.get(need.id)?.top ?? []);
        return tops.length === 0 ? 0 : tops.reduce((sum, top) => sum + top, 0) / tops.length;
      };
      [...level]
        .sort((a, b) => height(a) - height(b))
        .forEach((job, row) => {
          cards.set(job.id, { id: job.id, job, column, left: leftOf(column), top: TITLE_HEIGHT + row * (CARD_HEIGHT + ROW_GAP), width: cardWidth, height: CARD_HEIGHT });
        });
      rows = Math.max(rows, level.length);
      column++;
    }
  }
  const boxes = [...cards.values()];
  const links = routeLinks(
    boxes,
    jobs.flatMap((job) => (dependencies.get(job.id) ?? []).map((need) => ({ from: need.id, to: job.id }))),
  );
  return { stages, cards: boxes, links, width: Math.max(0, leftOf(column) - COLUMN_GAP), height: TITLE_HEIGHT + rows * (CARD_HEIGHT + ROW_GAP) };
}

/** The jobs of a stage that can start together, then those that wait for them. */
function levels(jobs: JobSummary[], dependencies: Map<string, JobSummary[]>): JobSummary[][] {
  const result: JobSummary[][] = [];
  let left = jobs;
  while (left.length > 0) {
    const ready = left.filter((job) => !(dependencies.get(job.id) ?? []).some((need) => left.includes(need)));
    // Jobs that wait for each other can't run; they still have to show.
    const level = ready.length > 0 ? ready : left;
    result.push(level);
    left = left.filter((job) => !level.includes(job));
  }
  return result;
}
