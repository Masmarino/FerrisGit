import { Component, ElementRef, afterRenderEffect, computed, input, linkedSignal, output, viewChild } from '@angular/core';
import { Button } from '@masmarino/gabarit/button';
import { GbtBytesPipe, GbtDateTimePipe } from '@masmarino/gabarit/format';
import { JobStatus } from '@masmarino/gabarit/job-status';
import { Stepper } from '@masmarino/gabarit/stepper';
import { JobSummary } from '../pipelines.service';
import { STATUS_LABELS, StageGroup, isNearBottom, jobDurationLabel, jobGlyphStatus, stageIndexOf, stageSteps } from '../pipeline-helpers';
import { activeLocale, t } from '../../shared/i18n/translator';
import { TranslocoPipe } from '@jsverse/transloco';

const purgeDate = () => new Intl.DateTimeFormat(activeLocale(), { day: 'numeric', month: 'long', year: 'numeric' });

@Component({
  selector: 'fg-pipeline-job',
  standalone: true,
  imports: [TranslocoPipe, Button, Stepper, JobStatus, GbtBytesPipe, GbtDateTimePipe],
  templateUrl: './pipeline-job.html',
  styleUrl: './pipeline-job.scss',
})
export class PipelineJob {
  job = input.required<JobSummary>();
  groups = input.required<StageGroup[]>();
  activeStageIndex = input.required<number>();
  now = input.required<number>();

  /** Whether this pipeline can run again, which a failed job then offers on its own. */
  canRerun = input(false);
  rerunning = input(false);
  /** Whether the viewer may start a manual job; the server decides for a protected branch. */
  canPlay = input(false);
  playing = input(false);
  downloading = input(false);

  stageSelected = output<string>();
  rerunRequested = output<void>();
  playRequested = output<void>();
  artifactsRequested = output<void>();

  // Following resets to true whenever another job is shown (the component instance is reused across jobs).
  protected readonly follow = linkedSignal<string, boolean>({ source: () => this.job().id, computation: () => true });
  private readonly logElement = viewChild<ElementRef<HTMLElement>>('logs');

  protected statusLabel = computed(() => STATUS_LABELS[this.job().status]);
  protected glyph = computed(() => jobGlyphStatus(this.job().status));
  protected duration = computed(() => jobDurationLabel(this.job(), this.now()));
  protected logPlaceholder = computed(() => {
    const { status, logsPurgedAt, noMatchingRunner, tags, image } = this.job();
    if (logsPurgedAt) {
      return t('pipelines.logsPurged', { date: purgeDate().format(new Date(logsPurgedAt)) });
    }
    if (status === 'manual') {
      return t('pipelines.waitsToBeStarted');
    }
    if (noMatchingRunner && image === null) {
      return t('pipelines.noRunner.withoutImage', { tags: tags.join(', ') });
    }
    if (noMatchingRunner) {
      return tags.length > 0 ? t('pipelines.noRunner.withTags', { tags: tags.join(', ') }) : t('pipelines.noRunner.atAll');
    }
    return status === 'skipped' ? t('pipelines.notStarted') : t('pipelines.noLogsYet');
  });

  protected readonly locale = activeLocale;
  /** A job that keeps artifacts but has none to give: it is over, and found nothing, failed before, or they expired. */
  protected artifactsGone = computed(() => {
    const { artifactPaths, artifacts, finishedAt } = this.job();
    return (artifactPaths?.length ?? 0) > 0 && !artifacts && finishedAt !== null;
  });

  protected steps = computed(() => stageSteps(this.groups()));
  protected selectedIndex = computed(() => stageIndexOf(this.groups(), this.job().stage));

  constructor() {
    afterRenderEffect(() => {
      const { logs, status } = this.job();
      void logs;
      const element = this.logElement()?.nativeElement;
      if (element && status === 'running' && this.follow()) {
        element.scrollTop = element.scrollHeight;
      }
    });
  }

  protected onStepSelected(index: number | null): void {
    const group = index === null ? undefined : this.groups()[index];
    if (group) {
      this.stageSelected.emit(group.name);
    }
  }

  protected onScroll(element: { scrollHeight: number; scrollTop: number; clientHeight: number }): void {
    this.follow.set(isNearBottom(element.scrollHeight, element.scrollTop, element.clientHeight));
  }
}
