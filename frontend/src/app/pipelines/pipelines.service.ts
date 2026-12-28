import { HttpClient, HttpParams } from '@angular/common/http';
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
  /** The workflow it ran, under `.ferrisgit/workflows/`. Null for the main pipeline file, absent on older servers. */
  workflow?: { key: string; name: string | null } | null;
}

/** What a workflow takes when started by hand. The value always travels as text. */
export interface WorkflowInput {
  type: 'string' | 'boolean' | 'choice';
  description: string | null;
  required: boolean;
  default: string | null;
  options: string[];
}

/** A pipeline file of a branch or a tag: the main one when `key` is null, or a workflow. */
export interface WorkflowFile {
  key: string | null;
  path: string;
  name: string | null;
  /** What starts it: `push`, `tag`, `merge_request`, `schedule`, `manual`. Empty when the file is invalid. */
  on: string[];
  inputs: Record<string, WorkflowInput>;
  /** Why it can't be used. */
  error: string | null;
}

export interface WorkflowList {
  ref: string;
  workflows: WorkflowFile[];
}

/** A workflow's name, else its key, else the main file's path. */
export function workflowLabel(file: Pick<WorkflowFile, 'key' | 'name'> & { path?: string }): string {
  return file.name ?? file.key ?? file.path ?? '';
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
  /** `null` for a job that runs directly on a runner's machine. */
  image?: string | null;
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
  /** What its `artifacts` keep; empty when it keeps nothing. */
  artifactPaths?: string[];
  /** The archive it kept, until it expires. */
  artifacts?: JobArtifacts | null;
  /** It waits for a runner, and none that serves the repository can take it: its tags, or the image it lacks. */
  noMatchingRunner?: boolean;
}

export interface JobArtifacts {
  sizeBytes: number;
  createdAt: string;
  expiresAt: string;
}

/** A machine-readable report a job attached to its pipeline. */
export type ReportFormat = 'sarif' | 'lcov' | 'cobertura' | 'cyclonedx' | 'junit';

export interface PipelineReport {
  id: string;
  jobId: string;
  /** `null` once the job is gone. */
  jobName: string | null;
  format: ReportFormat;
  name: string;
  sizeBytes: number;
  createdAt: string;
  /** What the download is saved as: `<job>-<name>.<format>.<extension>`. */
  fileName: string;
}

export interface PipelineDetail extends PipelineSummary {
  jobs: JobSummary[];
  /** What it was started with by hand. Not secret: anyone who reads the pipeline sees them. */
  variables?: Record<string, string>;
}

/** Exactly one of `branch` and `tag`. `variables` are the inputs of a workflow that declares some. */
export interface RunPipelineRequest {
  branch?: string;
  tag?: string;
  workflow?: string;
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

  /** The pipeline files of a branch or a tag, the default branch when `ref` is left out. */
  workflows(repositoryId: string, ref?: string) {
    const params = ref ? new HttpParams().set('ref', ref) : undefined;
    return this.http.get<WorkflowList>(`/api/repositories/${repositoryId}/workflows`, { params });
  }

  /** Starts a pipeline by hand: answers with the new one. */
  run(repositoryId: string, request: RunPipelineRequest) {
    return this.http.post<PipelineSummary>(`/api/repositories/${repositoryId}/pipelines`, request);
  }

  /** Starts a job that waits to be started by hand. */
  play(id: string, jobId: string) {
    return this.http.post<JobSummary>(`/api/pipelines/${id}/jobs/${jobId}/play`, {});
  }

  /** Through HttpClient, so the JWT goes with it. */
  downloadArtifacts(id: string, jobId: string) {
    return this.http.get(`/api/pipelines/${id}/jobs/${jobId}/artifacts`, { responseType: 'blob' });
  }

  reports(id: string) {
    return this.http.get<PipelineReport[]>(`/api/pipelines/${id}/reports`);
  }

  downloadReport(id: string, reportId: string) {
    return this.http.get(`/api/pipelines/${id}/reports/${reportId}`, { responseType: 'blob' });
  }

  /** The content of a report, to read it on the page. */
  reportText(id: string, reportId: string) {
    return this.http.get(`/api/pipelines/${id}/reports/${reportId}`, { responseType: 'text' });
  }

  /** Runs a failed job again, and what waited on it, in a new pipeline where the other jobs keep their result. */
  rerunJob(id: string, jobId: string) {
    return this.http.post<PipelineSummary>(`/api/pipelines/${id}/jobs/${jobId}/rerun`, {});
  }
}
