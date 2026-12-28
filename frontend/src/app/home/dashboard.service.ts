import { HttpClient } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';
import { Notification } from '../notifications/notifications.service';
import { SearchIssueResult, SearchMergeRequestResult, SearchRepositoryRef } from '../search/search.service';
import { UserRef } from '../shared/user-ref';

export interface DashboardIssue extends SearchIssueResult {
  assignee: UserRef | null;
}

export interface DashboardMergeRequest extends SearchMergeRequestResult {
  author: UserRef | null;
  pipeline: { id: string; status: 'pending' | 'running' | 'success' | 'failed' | 'canceled' } | null;
  /** Who reviewed its current commit, by username. */
  approvedBy: string[];
  changesRequestedBy: string[];
  /** Nothing the repository asks for is missing. */
  mergeable: boolean;
  /** The reader's role lets them merge it. */
  canMerge: boolean;
  /** `null` when its branches could not be compared. */
  changes: { files: number; additions: number; deletions: number } | null;
}

/** A manual job of a pipeline that succeeded, which the reader may start. */
export interface WaitingJob {
  id: string;
  name: string;
  pipelineId: string;
  refName: string;
  pipelineFinishedAt: string;
  repository: SearchRepositoryRef;
}

export interface DashboardResponse {
  assignedIssues: DashboardIssue[];
  authoredIssues: DashboardIssue[];
  authoredMergeRequests: DashboardMergeRequest[];
  mergeRequestsToReview: DashboardMergeRequest[];
  waitingJobs: WaitingJob[];
  activity: Notification[];
}

export interface DashboardProject {
  repository: SearchRepositoryRef;
  starred: boolean;
  /** Whether someone committed, day by day, today last. */
  days: boolean[];
  lastCommitAt: string | null;
  openMergeRequests: number;
}

@Injectable({ providedIn: 'root' })
export class DashboardService {
  private http = inject(HttpClient);

  get() {
    return this.http.get<DashboardResponse>('/api/dashboard');
  }

  projects() {
    return this.http.get<DashboardProject[]>('/api/dashboard/projects');
  }
}
