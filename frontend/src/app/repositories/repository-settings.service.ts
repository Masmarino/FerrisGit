import { HttpClient } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';
import { MemberRole } from './repositories.service';
import { MergeMethod } from '../merge-requests/merge-requests.service';

export interface RepositorySettings {
  pipelineFilePath: string;
  ciEnabled: boolean;
  requiredApprovals: number;
  /** A merge waits for the latest merge request pipeline, the one of the current source commit, to succeed. */
  pipelineMustSucceed: boolean;
  /** The merge method offered first, and used when a merge names none. */
  defaultMergeMethod: MergeMethod;
}

export interface ProtectedBranchRule {
  id: string;
  pattern: string;
  /** Approvals a merge into these branches needs, on top of the repository's own setting. */
  requiredApprovals: number;
  /** Checks that must have succeeded on the source commit: `pipeline`, `pipeline/<job>`. */
  requiredChecks: string[];
  createdAt: string;
}

export interface CiVariableSummary {
  id: string;
  key: string;
  masked: boolean;
  /** Only given to the jobs of protected branches, and of tags made by a Maintainer. */
  protected: boolean;
}

/** A pipeline that starts on its own, at the times of a cron expression, on a branch. */
export interface PipelineSchedule {
  id: string;
  description: string;
  /** Five fields: minute, hour, day of month, month, day of week. */
  cron: string;
  /** IANA name, such as `Europe/Paris`. */
  timezone: string;
  branch: string;
  /** The workflow it starts, under `.ferrisgit/workflows/`. Null, or absent on older servers, for the main pipeline file. */
  workflow?: string | null;
  variables: Record<string, string>;
  active: boolean;
  /** Whose rights its pipelines run with: whoever saved it last. `null` once that account is deleted. */
  owner: { id: string; username: string } | null;
  /** `null` while paused. */
  nextRunAt: string | null;
  lastRunAt: string | null;
  /** Why the last run started no pipeline. */
  lastError: string | null;
  lastPipeline: { id: string; status: string } | null;
  createdAt: string;
  updatedAt: string;
}

export interface PipelineScheduleRequest {
  description: string;
  cron: string;
  timezone: string;
  branch: string;
  workflow: string | null;
  variables: Record<string, string>;
  active: boolean;
}

/** Publishes some of the repository's branches and tags to another Git server. Its password never comes back. */
export interface PushMirror {
  id: string;
  /** An `https://` address with no credentials in it. */
  url: string;
  username: string | null;
  hasPassword: boolean;
  /** Branch patterns, where `*` stands for any run of characters. */
  branches: string[];
  tags: string[];
  /** Pushes only when a release is published: its tag, and the branches moved to its commit. */
  releasesOnly: boolean;
  forcePush: boolean;
  active: boolean;
  lastRunAt: string | null;
  lastSuccessAt: string | null;
  /** Why the last push failed. */
  lastError: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface PushMirrorRequest {
  url: string;
  username: string | null;
  /** Left out, the stored one stays; `''` removes it. */
  password?: string;
  branches: string[];
  tags: string[];
  releasesOnly: boolean;
  forcePush: boolean;
  active: boolean;
}

export interface CollaboratorSummary {
  userId: string;
  username: string;
  role: MemberRole;
  createdAt: string;
}

export interface WebhookSummary {
  id: string;
  url: string;
  events: string[];
  active: boolean;
  createdAt: string;
}

export interface WebhookDelivery {
  id: string;
  eventKind: string;
  httpStatus: number | null;
  success: boolean;
  errorMessage: string | null;
  createdAt: string;
}

export const WEBHOOK_EVENT_OPTIONS = [
  'merge_request_approved',
  'merge_request_changes_requested',
  'merge_request_commented',
  'merge_request_merged',
  'merge_request_closed',
  'collaborator_added',
  'collaborator_role_changed',
  'collaborator_removed',
  'pipeline_failed',
  'issue_assigned',
  'issue_commented',
  'issue_closed',
  'push_mirror_failed',
] as const;

@Injectable({ providedIn: 'root' })
export class RepositorySettingsService {
  private http = inject(HttpClient);

  get(repositoryId: string) {
    return this.http.get<RepositorySettings>(`/api/repositories/${repositoryId}/settings`);
  }

  update(repositoryId: string, update: Partial<RepositorySettings>) {
    return this.http.put<RepositorySettings>(`/api/repositories/${repositoryId}/settings`, update);
  }

  listProtectedBranches(repositoryId: string) {
    return this.http.get<ProtectedBranchRule[]>(`/api/repositories/${repositoryId}/protected-branches`);
  }

  protectBranch(repositoryId: string, pattern: string, requiredApprovals = 0, requiredChecks: string[] = []) {
    return this.http.post<ProtectedBranchRule>(`/api/repositories/${repositoryId}/protected-branches`, { pattern, requiredApprovals, requiredChecks });
  }

  updateProtectedBranch(repositoryId: string, id: string, update: { requiredApprovals?: number; requiredChecks?: string[] }) {
    return this.http.put<ProtectedBranchRule>(`/api/repositories/${repositoryId}/protected-branches/${id}`, update);
  }

  unprotectBranch(repositoryId: string, id: string) {
    return this.http.delete<void>(`/api/repositories/${repositoryId}/protected-branches/${id}`);
  }

  listPipelineSchedules(repositoryId: string) {
    return this.http.get<PipelineSchedule[]>(`/api/repositories/${repositoryId}/pipeline-schedules`);
  }

  createPipelineSchedule(repositoryId: string, request: PipelineScheduleRequest) {
    return this.http.post<PipelineSchedule>(`/api/repositories/${repositoryId}/pipeline-schedules`, request);
  }

  /** Replaces the whole schedule, and makes the caller its owner. */
  updatePipelineSchedule(repositoryId: string, id: string, request: PipelineScheduleRequest) {
    return this.http.put<PipelineSchedule>(`/api/repositories/${repositoryId}/pipeline-schedules/${id}`, request);
  }

  deletePipelineSchedule(repositoryId: string, id: string) {
    return this.http.delete<void>(`/api/repositories/${repositoryId}/pipeline-schedules/${id}`);
  }

  /** Starts the schedule's pipeline now, with the caller's rights. Answers the new pipeline. */
  runPipelineSchedule(repositoryId: string, id: string) {
    return this.http.post<{ id: string }>(`/api/repositories/${repositoryId}/pipeline-schedules/${id}/run`, null);
  }

  listPushMirrors(repositoryId: string) {
    return this.http.get<PushMirror[]>(`/api/repositories/${repositoryId}/push-mirrors`);
  }

  createPushMirror(repositoryId: string, request: PushMirrorRequest) {
    return this.http.post<PushMirror>(`/api/repositories/${repositoryId}/push-mirrors`, request);
  }

  /** Replaces the whole mirror. The password stays unless the request gives one. */
  updatePushMirror(repositoryId: string, id: string, request: PushMirrorRequest) {
    return this.http.put<PushMirror>(`/api/repositories/${repositoryId}/push-mirrors/${id}`, request);
  }

  deletePushMirror(repositoryId: string, id: string) {
    return this.http.delete<void>(`/api/repositories/${repositoryId}/push-mirrors/${id}`);
  }

  /** Pushes now; answers once it is over, with the mirror and its result. */
  syncPushMirror(repositoryId: string, id: string) {
    return this.http.post<PushMirror>(`/api/repositories/${repositoryId}/push-mirrors/${id}/sync`, null);
  }

  listCiVariables(repositoryId: string) {
    return this.http.get<CiVariableSummary[]>(`/api/repositories/${repositoryId}/ci-variables`);
  }

  /** Without `isProtected`, a new variable is protected and one being replaced keeps what it has. */
  setCiVariable(repositoryId: string, key: string, value: string, masked: boolean, isProtected?: boolean) {
    return this.http.post<CiVariableSummary>(`/api/repositories/${repositoryId}/ci-variables`, { key, value, masked, protected: isProtected });
  }

  /** Changes who receives a variable without its value, which nobody can read back. */
  setCiVariableProtection(repositoryId: string, id: string, isProtected: boolean) {
    return this.http.patch<CiVariableSummary>(`/api/repositories/${repositoryId}/ci-variables/${id}`, { protected: isProtected });
  }

  deleteCiVariable(repositoryId: string, id: string) {
    return this.http.delete<void>(`/api/repositories/${repositoryId}/ci-variables/${id}`);
  }

  listCollaborators(repositoryId: string) {
    return this.http.get<CollaboratorSummary[]>(`/api/repositories/${repositoryId}/collaborators`);
  }

  addCollaborator(repositoryId: string, username: string, role: string) {
    return this.http.post<void>(`/api/repositories/${repositoryId}/collaborators`, { username, role });
  }

  setCollaboratorRole(repositoryId: string, username: string, role: string) {
    return this.http.patch<void>(`/api/repositories/${repositoryId}/collaborators/${username}`, { role });
  }

  removeCollaborator(repositoryId: string, username: string) {
    return this.http.delete<void>(`/api/repositories/${repositoryId}/collaborators/${username}`);
  }

  listWebhooks(repositoryId: string) {
    return this.http.get<WebhookSummary[]>(`/api/repositories/${repositoryId}/webhooks`);
  }

  createWebhook(repositoryId: string, url: string, secret: string, events: string[]) {
    return this.http.post<WebhookSummary>(`/api/repositories/${repositoryId}/webhooks`, { url, secret, events });
  }

  deleteWebhook(repositoryId: string, id: string) {
    return this.http.delete<void>(`/api/repositories/${repositoryId}/webhooks/${id}`);
  }

  listWebhookDeliveries(repositoryId: string, id: string) {
    return this.http.get<WebhookDelivery[]>(`/api/repositories/${repositoryId}/webhooks/${id}/deliveries`);
  }
}
