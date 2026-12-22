import { HttpClient } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';
import { UserRef } from '../shared/user-ref';

export interface PipelineSummary {
  id: string;
  commitSha: string;
  /** The pushed branch or tag. Neither on a merge request pipeline, nor on one older than these fields. */
  branch?: string | null;
  tag?: string | null;
  status: 'pending' | 'running' | 'success' | 'failed' | 'canceled';
  createdAt: string;
  finishedAt: string | null;
  triggeredBy: UserRef | null;
  /** Null when it can't be resolved; the list endpoint only resolves it for the 50 newest pipelines. */
  commitMessage: string | null;
  /** The parser's message when the pipeline file was invalid. Such a pipeline fails from the start and has no job. */
  error: string | null;
  /** Set on a merge request pipeline, whose `commitSha` is the merge of the source branch into the target one. */
  mergeRequestId?: string | null;
  /** The source branch commit a merge request pipeline was made from. */
  sourceSha?: string | null;
  /** The pipeline this one runs again. */
  rerunOf?: string | null;
  /** What started it. `web` when someone did by hand, `schedule` for a schedule. Absent on servers older than this field. */
  source?: 'push' | 'merge_request_event' | 'web' | 'schedule';
  /** The schedule that started it, while it exists. */
  schedule?: { id: string; description: string } | null;
}

export interface JobSummary {
  id: string;
  stage: string;
  name: string;
  /**
   * `skipped` means it never started, because a job it depends on (or a previous stage) didn't succeed. `manual` means
   * it waits for someone to start it.
   */
  status: 'pending' | 'running' | 'success' | 'failed' | 'canceled' | 'skipped' | 'manual';
  needs: string[];
  tags: string[];
  logs: string;
  /** When log retention emptied this job's log; absent or null while the log is intact. */
  logsPurgedAt?: string | null;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
  /** Declared with `rules: { manual: true }`: it waits for someone to start it, and stays manual once started. */
  manual?: boolean;
  /** Who started it, for a manual job. */
  startedBy?: UserRef | null;
}

export interface PipelineDetail extends PipelineSummary {
  jobs: JobSummary[];
  /** What it was started with by hand. Not secret: anyone who reads the pipeline sees them. */
  variables?: Record<string, string>;
}

/** Exactly one of `branch` and `tag`. */
export interface RunPipelineRequest {
  branch?: string;
  tag?: string;
  variables: Record<string, string>;
}

@Injectable({ providedIn: 'root' })
export class PipelinesService {
  private http = inject(HttpClient);

  listForRepository(repositoryId: string) {
    return this.http.get<PipelineSummary[]>(`/api/repositories/${repositoryId}/pipelines`);
  }

  detail(id: string) {
    return this.http.get<PipelineDetail>(`/api/pipelines/${id}`);
  }

  cancel(id: string) {
    return this.http.post<void>(`/api/pipelines/${id}/cancel`, {});
  }

  /** Runs a finished pipeline again: answers with the new one. */
  rerun(id: string) {
    return this.http.post<PipelineSummary>(`/api/pipelines/${id}/rerun`, {});
  }

  /** Starts a pipeline by hand: answers with the new one. */
  run(repositoryId: string, request: RunPipelineRequest) {
    return this.http.post<PipelineSummary>(`/api/repositories/${repositoryId}/pipelines`, request);
  }

  /** Starts a job that waits to be started by hand. */
  play(id: string, jobId: string) {
    return this.http.post<JobSummary>(`/api/pipelines/${id}/jobs/${jobId}/play`, {});
  }

  /** Runs a failed job again, and what waited on it, in a new pipeline where the other jobs keep their result. */
  rerunJob(id: string, jobId: string) {
    return this.http.post<PipelineSummary>(`/api/pipelines/${id}/jobs/${jobId}/rerun`, {});
  }
}
