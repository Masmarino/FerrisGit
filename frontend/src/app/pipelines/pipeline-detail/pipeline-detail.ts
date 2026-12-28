import { HttpErrorResponse } from '@angular/common/http';
import { Component, OnDestroy, OnInit, computed, effect, inject, input, signal, untracked } from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { forkJoin } from 'rxjs';
import { Alert } from '@masmarino/gabarit/alert';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { EmptyState } from '@masmarino/gabarit/empty-state';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { JobSummary, PipelineDetail as PipelineDetailModel, PipelineReport, PipelineSummary, PipelinesService } from '../pipelines.service';
import { PageTitleService } from '../../shell/page-title.service';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { MergeRequestsService } from '../../merge-requests/merge-requests.service';
import { canWrite } from '../../repositories/repository-role';
import { mergeResults, readJunit, TestResults } from '../junit';
import { durationLabel, isTerminal, pipelineLink } from '../pipeline-helpers';
import { failureOrigin } from '../pipeline-past';
import { NgTemplateOutlet } from '@angular/common';
import { injectIsPhone } from '../../shared/layout/is-phone';
import { pipelineHeadline } from '../pipeline-headline';
import { PipelineCause } from '../pipeline-cause/pipeline-cause';
import { PipelineFailure } from '../pipeline-failure/pipeline-failure';
import { PipelineOverview } from '../pipeline-overview/pipeline-overview';
import { PipelineJob } from '../pipeline-job/pipeline-job';
import { PipelineReports } from '../pipeline-reports/pipeline-reports';
import { TranslocoPipe } from '@jsverse/transloco';
import { t } from '../../shared/i18n/translator';
import { PersonHue } from '../../shared/person/person-hue';

const POLL_INTERVAL_MS = 3000;
const TICK_INTERVAL_MS = 1000;
/** How many failed jobs show the end of their log on the page; the others are a click away. */
const MAX_FAILURES = 3;

@Component({
  selector: 'fg-pipeline-detail',
  standalone: true,
  imports: [NgTemplateOutlet, PersonHue, TranslocoPipe, Button, EmptyState, RouterLink, GbtDateTimePipe, GbtRelativeTimePipe, PageHeader, PipelineOverview, PipelineFailure, PipelineCause, PipelineJob, PipelineReports, Avatar, Badge, Alert],
  templateUrl: './pipeline-detail.html',
  styleUrl: './pipeline-detail.scss',
})
export class PipelineDetail implements OnInit, OnDestroy {
  repositoryId = input.required<string>();
  pipelineId = input.required<string>();
  path = input.required<string[]>();
  jobId = input<string | null>(null);

  private pipelines = inject(PipelinesService);
  private pageTitle = inject(PageTitleService);
  private toast = inject(GbtToastService);
  private repositoryContext = inject(RepositoryContextService);
  private router = inject(Router);
  private mergeRequests = inject(MergeRequestsService);
  private pollHandle: ReturnType<typeof setInterval> | null = null;
  private tickHandle: ReturnType<typeof setInterval> | null = null;
  private destroyed = false;
  // Captured per in-flight request: a response that arrives after a newer request started (out-of-order delivery, or
  // overlap with a poll tick) is dropped.
  private requestSeq = 0;

  protected phone = injectIsPhone();
  protected pipeline = signal<PipelineDetailModel | null>(null);
  protected now = signal(Date.now());
  protected role = computed(() => this.repositoryContext.current()?.role ?? null);
  protected canCancel = computed(() => {
    const status = this.pipeline()?.status;
    const role = this.role();
    return (status === 'pending' || status === 'running') && canWrite(role);
  });
  protected canRerun = computed(() => {
    const pipeline = this.pipeline();
    return pipeline !== null && isTerminal(pipeline.status) && pipeline.jobs.length > 0 && canWrite(this.role());
  });
  protected rerunning = signal(false);
  /** Contributors and above may start a manual job; the server decides for a protected branch. */
  protected canPlay = computed(() => canWrite(this.role()));
  protected playing = signal<string | null>(null);
  protected downloading = signal<string | null>(null);
  /** What the jobs attached: read with the pipeline, so that a running pipeline shows them as they arrive. */
  protected reports = signal<PipelineReport[]>([]);
  protected downloadingReport = signal<string | null>(null);
  /** What the test reports of a failed pipeline say. */
  protected testResults = signal<TestResults | null>(null);
  private readResultsOf: string | null = null;
  /** The other pipelines of the repository, to say since when this one fails or how long it still has. */
  protected past = signal<PipelineSummary[]>([]);
  protected defaultBranch = signal<string | null>(null);
  private readPastOf: string | null = null;

  protected headline = computed(() => {
    const pipeline = this.pipeline();
    return pipeline ? pipelineHeadline(pipeline, this.testResults()) : '';
  });
  protected failedJobs = computed(() => this.pipeline()?.jobs.filter((job) => job.status === 'failed') ?? []);
  protected shownFailures = computed(() => this.failedJobs().slice(0, MAX_FAILURES));
  /** The job to run again on its own: offered when there is no doubt which. */
  protected onlyFailedJob = computed(() => (this.failedJobs().length === 1 ? this.failedJobs()[0] : null));
  protected origin = computed(() => {
    const pipeline = this.pipeline();
    return pipeline?.status === 'failed' ? failureOrigin(pipeline, this.past(), this.defaultBranch()) : null;
  });
  protected failedTests = computed(() => this.testResults()?.failed ?? []);
  protected hasCause = computed(() => this.origin() !== null || this.failedTests().length > 0);
  /** They wait for a runner nobody has registered. */
  protected someNeedAMachine = computed(() => this.jobsWithoutRunner().some((job) => job.image === null));
  protected jobsWithoutRunner = computed<JobSummary[]>(() => this.pipeline()?.jobs.filter((job) => job.noMatchingRunner) ?? []);
  protected variables = computed(() => Object.entries(this.pipeline()?.variables ?? {}));
  protected currentJob = computed(() => this.pipeline()?.jobs.find((job) => job.id === this.jobId()) ?? null);
  protected pipelineDuration = computed(() => {
    const pipeline = this.pipeline();
    if (!pipeline) {
      return '—';
    }
    // Pipelines finished before migration 0003 have no finishedAt, so counting up to "now" would be wrong.
    if (isTerminal(pipeline.status) && pipeline.finishedAt === null) {
      return '—';
    }
    return durationLabel(pipeline.createdAt, pipeline.finishedAt, this.now());
  });

  constructor() {
    // The router keeps this component when it goes from a pipeline to another, as after a re-run.
    effect(() => {
      this.pipelineId();
      untracked(() => {
        this.stopTimers();
        this.pipeline.set(null);
        this.reports.set([]);
        this.testResults.set(null);
        this.past.set([]);
        this.refresh();
      });
    });
  }

  ngOnInit(): void {
    this.pageTitle.set(t('pipelines.title'));
  }

  ngOnDestroy(): void {
    this.destroyed = true;
    this.stopTimers();
  }

  protected summaryLink(): string[] {
    return pipelineLink(this.path(), this.pipelineId());
  }

  protected pipelineLinkTo(pipelineId: string): string[] {
    return pipelineLink(this.path(), pipelineId);
  }

  private stopTimers(): void {
    if (this.pollHandle !== null) {
      clearInterval(this.pollHandle);
      this.pollHandle = null;
    }
    if (this.tickHandle !== null) {
      clearInterval(this.tickHandle);
      this.tickHandle = null;
    }
  }

  private refresh(): void {
    const seq = ++this.requestSeq;
    this.pipelines.detail(this.pipelineId()).subscribe({
      next: (detail) => {
        if (this.destroyed || seq !== this.requestSeq) {
          return;
        }
        this.pipeline.set(detail);
        this.refreshReports(seq);
        this.readPast(detail);
        this.pageTitle.set(t('pipelines.titleNumber', { id: detail.id.slice(0, 8) }));
        this.now.set(Date.now());
        const stillRunning = !isTerminal(detail.status);
        if (stillRunning && this.pollHandle === null) {
          this.pollHandle = setInterval(() => this.refresh(), POLL_INTERVAL_MS);
          this.tickHandle = setInterval(() => this.now.set(Date.now()), TICK_INTERVAL_MS);
        } else if (!stillRunning) {
          this.stopTimers();
        }
      },
      error: () => {
        if (!this.destroyed && seq === this.requestSeq) {
          this.toast.show(t('pipelines.loadFailedToast'), 'error');
        }
      },
    });
  }

  /** A list that fails to load stays as it was: the pipeline itself still shows. */
  private refreshReports(seq: number): void {
    this.pipelines.reports(this.pipelineId()).subscribe({
      next: (reports) => {
        if (!this.destroyed && seq === this.requestSeq) {
          this.reports.set(reports);
          this.readResults(reports);
        }
      },
      error: () => undefined,
    });
  }

  /** Once per failed pipeline, when it is over: its reports won't change any more. */
  private readResults(reports: PipelineReport[]): void {
    const pipeline = this.pipeline();
    const junit = reports.filter((report) => report.format === 'junit');
    if (pipeline?.status !== 'failed' || this.readResultsOf === pipeline.id || junit.length === 0) {
      return;
    }
    this.readResultsOf = pipeline.id;
    forkJoin(junit.map((report) => this.pipelines.reportText(pipeline.id, report.id))).subscribe({
      next: (contents) => {
        if (this.pipeline()?.id === pipeline.id) {
          this.testResults.set(mergeResults(contents.flatMap((content) => readJunit(content) ?? [])));
        }
      },
      error: () => undefined,
    });
  }

  /** Once per status, for those it helps to compare: running, or failed. The page does without when it can't load. */
  private readPast(pipeline: PipelineDetailModel): void {
    const key = `${pipeline.id}:${pipeline.status}`;
    if (this.readPastOf === key || pipeline.error || pipeline.status === 'success' || pipeline.status === 'canceled' || pipeline.status === 'pending') {
      return;
    }
    this.readPastOf = key;
    this.pipelines.listForRepository(this.repositoryId()).subscribe({
      next: (list) => {
        if (this.pipeline()?.id === pipeline.id) {
          this.past.set(list);
        }
      },
      error: () => undefined,
    });
    if (pipeline.status === 'failed' && this.defaultBranch() === null) {
      this.mergeRequests.listBranches(this.repositoryId()).subscribe({ next: (branches) => this.defaultBranch.set(branches.find((branch) => branch.isDefault)?.name ?? null), error: () => undefined });
    }
  }

  /** Saves a report through a synthetic `<a download>`, under the name the server gives it. */
  protected downloadReport(report: PipelineReport): void {
    if (this.downloadingReport() !== null) {
      return;
    }
    this.downloadingReport.set(report.id);
    this.pipelines.downloadReport(this.pipelineId(), report.id).subscribe({
      next: (blob) => {
        this.downloadingReport.set(null);
        const objectUrl = URL.createObjectURL(blob);
        const link = document.createElement('a');
        link.href = objectUrl;
        link.download = report.fileName;
        link.click();
        URL.revokeObjectURL(objectUrl);
      },
      error: () => {
        this.downloadingReport.set(null);
        this.toast.show(t('pipelines.reports.failed'), 'error');
      },
    });
  }

  cancel(): void {
    this.pipelines.cancel(this.pipelineId()).subscribe({
      next: () => {
        this.toast.show(t('pipelines.canceled'));
        this.refresh();
      },
      error: () => this.toast.show(t('pipelines.cancelFailed'), 'error'),
    });
  }

  /** Runs the whole pipeline again, or only `jobId` and what waited on it, then shows the new pipeline. */
  protected rerun(jobId?: string): void {
    if (this.rerunning()) {
      return;
    }
    this.rerunning.set(true);
    const id = this.pipelineId();
    (jobId === undefined ? this.pipelines.rerun(id) : this.pipelines.rerunJob(id, jobId)).subscribe({
      next: (started) => {
        this.rerunning.set(false);
        this.toast.show(t('pipelines.rerunStarted'));
        void this.router.navigate(this.pipelineLinkTo(started.id));
      },
      error: (error: HttpErrorResponse) => {
        this.rerunning.set(false);
        this.toast.show(this.rerunRefusal(error.status), 'error');
      },
    });
  }

  /** Starts a manual job, then follows the pipeline it reopens. */
  protected play(jobId: string): void {
    if (this.playing() !== null) {
      return;
    }
    this.playing.set(jobId);
    this.pipelines.play(this.pipelineId(), jobId).subscribe({
      next: () => {
        this.playing.set(null);
        this.toast.show(t('pipelines.play.started'));
        this.refresh();
      },
      error: (error: HttpErrorResponse) => {
        this.playing.set(null);
        this.toast.show(error.status === 403 ? t('pipelines.play.protected') : error.status === 409 ? t('pipelines.play.alreadyStarted') : t('pipelines.play.failed'), 'error');
        this.refresh();
      },
    });
  }

  /** Saves the job's archive through a synthetic `<a download>`, under the name the server gives it. */
  protected downloadArtifacts(job: JobSummary): void {
    if (this.downloading() !== null) {
      return;
    }
    this.downloading.set(job.id);
    this.pipelines.downloadArtifacts(this.pipelineId(), job.id).subscribe({
      next: (blob) => {
        this.downloading.set(null);
        const objectUrl = URL.createObjectURL(blob);
        const link = document.createElement('a');
        link.href = objectUrl;
        link.download = `${job.name}-artifacts.tar.gz`;
        link.click();
        URL.revokeObjectURL(objectUrl);
      },
      error: (error: HttpErrorResponse) => {
        this.downloading.set(null);
        this.toast.show(error.status === 404 ? t('pipelines.artifacts.expired') : t('pipelines.artifacts.failed'), 'error');
        this.refresh();
      },
    });
  }

  private rerunRefusal(status: number): string {
    if (status === 403) {
      return t('pipelines.rerunProtected');
    }
    if (status === 409) {
      return t('pipelines.rerunAlreadyRunning');
    }
    return status === 400 && this.pipeline()?.mergeRequestId ? t('pipelines.rerunOutdated') : t('pipelines.rerunFailed');
  }
}
