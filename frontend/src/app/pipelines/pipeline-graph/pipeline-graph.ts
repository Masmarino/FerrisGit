import { afterNextRender, Component, computed, DestroyRef, ElementRef, inject, input, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { JobStatus } from '@masmarino/gabarit/job-status';
import { jobDurationLabel, jobGlyphStatus, pipelineLink, STATUS_LABELS } from '../pipeline-helpers';
import { JobSummary } from '../pipelines.service';
import { layoutJobs } from './graph-layout';

/** Around the board, in px, so that the outline of a focused job isn't cut. */
const PADDING = 4;

/** Which job waits for which. The links of the job under the pointer, or with the focus, stand out. */
@Component({
  selector: 'fg-pipeline-graph',
  standalone: true,
  imports: [RouterLink, TranslocoPipe, JobStatus],
  templateUrl: './pipeline-graph.html',
  styleUrl: './pipeline-graph.scss',
})
export class PipelineGraph {
  jobs = input.required<JobSummary[]>();
  dependencies = input.required<Map<string, JobSummary[]>>();
  path = input.required<string[]>();
  pipelineId = input.required<string>();
  selectedJobId = input<string | null>(null);
  now = input.required<number>();

  protected readonly statusLabels = STATUS_LABELS;
  protected readonly glyph = jobGlyphStatus;

  private host = inject<ElementRef<HTMLElement>>(ElementRef);
  private availableWidth = signal(0);

  protected layout = computed(() => layoutJobs(this.jobs(), this.dependencies(), this.availableWidth()));
  protected pointed = signal<string | null>(null);

  /** The links of the pointed job come last, over the others. */
  protected links = computed(() => {
    const pointed = this.pointed();
    return this.layout()
      .links.map((link) => ({ ...link, isPointed: link.from === pointed || link.to === pointed }))
      .sort((a, b) => Number(a.isPointed) - Number(b.isPointed));
  });

  constructor() {
    const destroyRef = inject(DestroyRef);
    afterNextRender(() => {
      const element = this.host.nativeElement.querySelector('.pipeline-graph') as HTMLElement;
      const measure = () => this.availableWidth.set(element.clientWidth - 2 * PADDING);
      measure();
      if (typeof ResizeObserver !== 'undefined') {
        const observer = new ResizeObserver(measure);
        observer.observe(element);
        destroyRef.onDestroy(() => observer.disconnect());
      }
    });
  }

  protected jobLink(job: JobSummary): string[] {
    return pipelineLink(this.path(), this.pipelineId(), 'jobs', job.id);
  }

  protected duration(job: JobSummary): string {
    return jobDurationLabel(job, this.now());
  }

  protected needsOf(job: JobSummary): string {
    return (this.dependencies().get(job.id) ?? []).map((need) => need.name).join(', ');
  }
}
