import { Component, computed, input, output, signal } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { SegmentedControl, SegmentedControlOption } from '@masmarino/gabarit/segmented-control';
import { t, tn } from '../../shared/i18n/translator';
import { injectIsPhone } from '../../shared/layout/is-phone';
import { directDependencies, longestChain } from '../job-dependencies';
import { formatDuration, isTerminal } from '../pipeline-helpers';
import { PipelineDetail, PipelineSummary } from '../pipelines.service';
import { remainingTime } from '../pipeline-past';
import { PipelineGraph } from '../pipeline-graph/pipeline-graph';
import { PipelineTimeline } from '../pipeline-timeline/pipeline-timeline';

type View = 'time' | 'dependencies';

/** « a, b puis c ». */
function inOrder(names: string[]): string {
  const [last, ...before] = [...names].reverse();
  return before.length === 0 ? last : `${before.reverse().join(', ')} ${t('pipelines.then')} ${last}`;
}

/** The jobs of a pipeline, by the time they took or by what they wait for. */
@Component({
  selector: 'fg-pipeline-overview',
  standalone: true,
  imports: [TranslocoPipe, SegmentedControl, PipelineTimeline, PipelineGraph],
  templateUrl: './pipeline-overview.html',
  styleUrl: './pipeline-overview.scss',
})
export class PipelineOverview {
  pipeline = input.required<PipelineDetail>();
  path = input.required<string[]>();
  selectedJobId = input<string | null>(null);
  now = input.required<number>();
  canPlay = input(false);
  playing = input<string | null>(null);
  /** The other pipelines of the repository, from which the time left is estimated. */
  past = input<PipelineSummary[]>([]);

  playRequested = output<string>();

  protected phone = injectIsPhone();
  protected running = computed(() => !isTerminal(this.pipeline().status));
  protected view = signal<View>('time');
  protected views = computed<SegmentedControlOption<View>[]>(() => [
    { value: 'time', label: t('pipelines.views.time') },
    { value: 'dependencies', label: t('pipelines.views.dependencies') },
  ]);

  protected dependencies = computed(() => directDependencies(this.pipeline().jobs));
  protected keptBefore = computed(() => (this.pipeline().rerunOf ? this.pipeline().createdAt : null));

  /** What to make of the durations: how long is left, or which jobs to shorten. */
  protected remark = computed<string | null>(() => {
    const pipeline = this.pipeline();
    if (!isTerminal(pipeline.status)) {
      const remaining = pipeline.status === 'running' ? remainingTime(pipeline, this.past(), this.now()) : null;
      return remaining === null ? null : t('pipelines.remaining', { duration: formatDuration(remaining) });
    }
    if (pipeline.rerunOf) {
      return null;
    }
    const ran = pipeline.jobs.filter((job) => job.startedAt && job.finishedAt);
    const chain = longestChain(ran, this.dependencies());
    return chain.length === 0 || chain.length === ran.length ? null : tn('pipelines.longestChain', chain.length, { jobs: inOrder(chain.map((job) => job.name)) });
  });
}
