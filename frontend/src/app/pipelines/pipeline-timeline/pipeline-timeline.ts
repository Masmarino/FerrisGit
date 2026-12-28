import { Component, computed, input, output } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { JobStatus } from '@masmarino/gabarit/job-status';
import { t } from '../../shared/i18n/translator';
import { injectIsPhone } from '../../shared/layout/is-phone';
import { blockersOf } from '../job-dependencies';
import { groupByStage, jobDurationLabel, jobGlyphStatus, pipelineLink, STATUS_LABELS } from '../pipeline-helpers';
import { JobSummary } from '../pipelines.service';

/** Room kept on the right for what is written after the last bar, in percent. */
const LABEL_ROOM = 22;
const PHONE_LABEL_ROOM = 32;
const MIN_WIDTH = 0.6;
const WAITING_WIDTH = 6;

interface TimelineRow {
  job: JobSummary;
  /** On the first job of a stage only. */
  stage: string | null;
  /** In percent of the track. `null` for a job kept from the pipeline this one runs again. */
  bar: { left: number; width: number } | null;
  /** It didn't run: the bar only marks where it would. */
  isWaiting: boolean;
  label: string;
}

/** When each job ran, on one scale: what ran together and what waited shows at a glance. */
@Component({
  selector: 'fg-pipeline-timeline',
  standalone: true,
  imports: [RouterLink, TranslocoPipe, Button, JobStatus],
  templateUrl: './pipeline-timeline.html',
  styleUrl: './pipeline-timeline.scss',
})
export class PipelineTimeline {
  jobs = input.required<JobSummary[]>();
  dependencies = input.required<Map<string, JobSummary[]>>();
  path = input.required<string[]>();
  pipelineId = input.required<string>();
  selectedJobId = input<string | null>(null);
  now = input.required<number>();
  /** Jobs that ran before it were kept from the pipeline it runs again. */
  keptBefore = input<string | null>(null);
  canPlay = input(false);
  playing = input<string | null>(null);

  playRequested = output<string>();

  private phone = injectIsPhone();

  protected readonly statusLabels = STATUS_LABELS;
  protected readonly glyph = jobGlyphStatus;

  protected rows = computed<TimelineRow[]>(() => {
    const spans = new Map(this.jobs().flatMap((job) => (job.startedAt && !this.isKept(job) ? [[job.id, this.span(job)] as const] : [])));
    const start = Math.min(...[...spans.values()].map((span) => span.from));
    const end = Math.max(...[...spans.values()].map((span) => span.to));
    const scale = spans.size === 0 ? 0 : (100 - (this.phone() ? PHONE_LABEL_ROOM : LABEL_ROOM)) / Math.max(1000, end - start);

    // When a job that didn't run could have: after the last of those it waits for, however far before it.
    const readyAt = (job: JobSummary): number => Math.max(start, ...(this.dependencies().get(job.id) ?? []).map((need) => spans.get(need.id)?.to ?? readyAt(need)));

    return groupByStage(this.jobs()).flatMap(({ name, jobs }) =>
      jobs.map((job, i) => {
        const base = { job, stage: i === 0 ? name : null };
        if (this.isKept(job)) {
          return { ...base, bar: null, isWaiting: false, label: t('pipelines.kept', { duration: jobDurationLabel(job, this.now()) }) };
        }
        const span = spans.get(job.id);
        if (span) {
          return { ...base, bar: { left: (span.from - start) * scale, width: Math.max(MIN_WIDTH, (span.to - span.from) * scale) }, isWaiting: false, label: jobDurationLabel(job, this.now()) };
        }
        return { ...base, bar: { left: spans.size === 0 ? 0 : (readyAt(job) - start) * scale, width: WAITING_WIDTH }, isWaiting: true, label: this.waitingLabel(job) };
      }),
    );
  });

  protected jobLink(job: JobSummary): string[] {
    return pipelineLink(this.path(), this.pipelineId(), 'jobs', job.id);
  }

  private span(job: JobSummary): { from: number; to: number } {
    const from = Date.parse(job.startedAt!);
    return { from, to: Math.max(from, job.finishedAt ? Date.parse(job.finishedAt) : this.now()) };
  }

  private isKept(job: JobSummary): boolean {
    const since = this.keptBefore();
    return since !== null && job.startedAt !== null && Date.parse(job.startedAt) < Date.parse(since);
  }

  private waitingLabel(job: JobSummary): string {
    if (job.status === 'skipped') {
      const blockers = blockersOf(job, this.dependencies());
      return blockers.length === 0 ? STATUS_LABELS.skipped : t('pipelines.blockedBy', { jobs: blockers.map((blocker) => blocker.name).join(', ') });
    }
    return STATUS_LABELS[job.status];
  }
}
