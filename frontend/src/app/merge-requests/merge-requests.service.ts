import { HttpClient } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';
import { map } from 'rxjs';
import { Label } from '../labels/labels.service';
import { UserRef } from '../shared/user-ref';
import { PipelineSummary } from '../pipelines/pipelines.service';
import { CommitInfo } from '../repositories/repositories.service';
import { allPages } from '../shared/all-pages';

export type { UserRef } from '../shared/user-ref';

export interface BranchInfo {
  name: string;
  tipSha: string;
  isDefault: boolean;
}

export interface MergeRequestSummary {
  id: string;
  sourceBranch: string;
  targetBranch: string;
  title: string;
  description: string;
  status: 'open' | 'merged' | 'closed';
  mergeCommitSha: string | null;
  createdAt: string;
  closedAt: string | null;
  milestoneId: string | null;
  labels: Label[];
  author: UserRef | null;
  commentCount: number;
  /** The latest merge request pipeline, `null` before the first one. */
  pipeline: MergeRequestPipeline | null;
}

/** A pipeline run on the source branch merged into the target one: `commitSha` is that merge, `sourceSha` the source tip. */
export interface MergeRequestPipeline {
  id: string;
  status: PipelineSummary['status'];
  commitSha: string;
  sourceSha: string;
  createdAt: string;
  finishedAt: string | null;
}

export interface BranchComparison {
  /** Newest first. */
  commits: CommitInfo[];
  /** Commits of the target branch the source one doesn't have yet. */
  behind: number;
}

export interface MergeRequestDiff {
  files: FileDiff[];
  sourceSha: string | null;
}

export interface SplitDiffRow {
  oldLine: number | null;
  oldContent: string | null;
  newLine: number | null;
  newContent: string | null;
  kind: 'context' | 'added' | 'removed' | 'modified';
}

export interface Hunk {
  rows: SplitDiffRow[];
}

export interface FileDiff {
  path: string;
  change: 'added' | 'modified' | 'deleted' | 'binary' | 'too_large';
  hunks: Hunk[];
  /** Rows of the file left out of `hunks`: unchanged ones, or all of them when the file is too long to show at once. */
  hiddenRows: number;
}

export interface Comment {
  id: string;
  /** `null` once the author's account is deleted; the comment stays. */
  authorId: string | null;
  author: UserRef | null;
  body: string;
  createdAt: string;
  replyToId: string | null;
  filePath: string | null;
  lineNumber: number | null;
  endLine: number | null;
  side: 'old' | 'new' | null;
  outdated: boolean;
  resolved: boolean;
  suggestedContent: string | null;
  appliedAt: string | null;
  appliedCommitSha: string | null;
}

export interface Review {
  userId: string;
  username: string;
  decision: 'approved' | 'changes_requested';
  stale: boolean;
  createdAt: string;
}

export interface ReviewSummary {
  reviews: Review[];
  requiredApprovals: number;
  liveApprovalCount: number;
  blocked: boolean;
}

export interface ExcerptLine {
  line: number | null;
  kind: 'context' | 'added' | 'removed';
  content: string;
}

export type MergeRequestEventKind = 'review_submitted' | 'labels_changed' | 'milestone_changed' | 'title_changed' | 'commits_pushed' | 'merged' | 'closed';

export interface TimelineComment {
  type: 'comment';
  id: string;
  createdAt: string;
  author: UserRef | null;
  body: string;
}

export interface TimelineThread {
  type: 'thread';
  id: string;
  createdAt: string;
  filePath: string;
  lineNumber: number;
  endLine: number | null;
  side: 'old' | 'new';
  outdated: boolean;
  resolved: boolean;
  resolvedBy: UserRef | null;
  resolvedAt: string | null;
  excerpt: ExcerptLine[];
  root: Comment;
  replies: Comment[];
}

export interface TimelineEvent {
  type: 'event';
  id: string;
  createdAt: string;
  actor: UserRef | null;
  kind: MergeRequestEventKind;
  payload: Record<string, unknown>;
}

export interface TimelinePipeline extends MergeRequestPipeline {
  type: 'pipeline';
  triggeredBy: UserRef | null;
}

export type TimelineItem = TimelineComment | TimelineThread | TimelineEvent | TimelinePipeline;

export interface TimelineResponse {
  author: UserRef | null;
  items: TimelineItem[];
}

/** How a merge request lands: a merge commit, one squashed commit, or its commits rebased onto the target. */
export type MergeMethod = 'merge' | 'squash' | 'rebase';

/** One thing a merge needs, `met` or not. `message` (the server's words) says what is missing, `null` when met. */
export type MergeCondition =
  | { kind: 'approvals'; met: boolean; required: number; given: number; message: string | null }
  | { kind: 'noChangesRequested'; met: boolean; requestedBy: string[]; message: string | null }
  | { kind: 'check'; met: boolean; name: string; status: PipelineSummary['status'] | 'skipped' | null; message: string | null };

export interface Mergeability {
  mergeable: boolean;
  conditions: MergeCondition[];
}

export type MergeAttemptResult = (MergeRequestSummary & { outcome: 'merged' }) | { outcome: 'conflicting' };

export interface CreateMergeRequestPayload {
  sourceBranch: string;
  targetBranch: string;
  title: string;
  description: string;
}

@Injectable({ providedIn: 'root' })
export class MergeRequestsService {
  private http = inject(HttpClient);

  listBranches(repositoryId: string) {
    return this.http.get<BranchInfo[]>(`/api/repositories/${repositoryId}/branches`);
  }

  listForRepository(repositoryId: string, filters: { labelIds?: string[]; milestoneId?: string } = {}) {
    const params: Record<string, string> = {};
    if (filters.labelIds?.length) {
      params['labelIds'] = filters.labelIds.join(',');
    }
    if (filters.milestoneId) {
      params['milestoneId'] = filters.milestoneId;
    }
    return allPages((page) =>
      this.http.get<MergeRequestSummary[]>(`/api/repositories/${repositoryId}/merge-requests`, { params: page > 1 ? { ...params, page } : params }),
    );
  }

  create(repositoryId: string, payload: CreateMergeRequestPayload) {
    return this.http.post<MergeRequestSummary>(`/api/repositories/${repositoryId}/merge-requests`, payload);
  }

  detail(id: string) {
    return this.http.get<MergeRequestSummary>(`/api/merge-requests/${id}`);
  }

  update(mergeRequestId: string, title: string, description: string, milestoneId: string | null) {
    return this.http.patch<MergeRequestSummary>(`/api/merge-requests/${mergeRequestId}`, { title, description, milestoneId });
  }

  /** The changes, with the commit of the source branch they were read at. */
  diff(id: string) {
    return this.http
      .get<FileDiff[]>(`/api/merge-requests/${id}/diff`, { params: { bounded: true }, observe: 'response' })
      .pipe(map((response): MergeRequestDiff => ({ files: response.body ?? [], sourceSha: response.headers.get('ferrisgit-source-sha') })));
  }

  /** One file, however long: its changes, or with `full` every line of it. Empty when the file is no longer in the diff. */
  fileDiff(id: string, path: string, full: boolean) {
    return this.http.get<FileDiff[]>(`/api/merge-requests/${id}/diff`, { params: { path, full } });
  }

  /** What the source branch brings; `null` once the merge request is over or a branch is gone. */
  commits(id: string) {
    return this.http.get<BranchComparison | null>(`/api/merge-requests/${id}/commits`);
  }

  timeline(id: string) {
    return this.http.get<TimelineResponse>(`/api/merge-requests/${id}/timeline`);
  }

  listComments(id: string) {
    return this.http.get<Comment[]>(`/api/merge-requests/${id}/comments`);
  }

  addComment(mergeRequestId: string, body: string, options?: { replyToId?: string; filePath?: string; lineNumber?: number; endLine?: number; side?: 'old' | 'new'; suggestedContent?: string }) {
    return this.http.post<Comment>(`/api/merge-requests/${mergeRequestId}/comments`, { body, ...options });
  }

  resolveComment(mergeRequestId: string, commentId: string) {
    return this.http.post<void>(`/api/merge-requests/${mergeRequestId}/comments/${commentId}/resolve`, {});
  }

  unresolveComment(mergeRequestId: string, commentId: string) {
    return this.http.post<void>(`/api/merge-requests/${mergeRequestId}/comments/${commentId}/unresolve`, {});
  }

  applySuggestion(mergeRequestId: string, commentId: string) {
    return this.http.post<Comment>(`/api/merge-requests/${mergeRequestId}/comments/${commentId}/apply-suggestion`, {});
  }

  listReviews(id: string) {
    return this.http.get<ReviewSummary>(`/api/merge-requests/${id}/reviews`);
  }

  /** With the commit that was read, the server refuses to count the review for commits pushed since. */
  submitReview(id: string, decision: 'approved' | 'changes_requested', sourceSha: string | null) {
    return this.http.post<Review>(`/api/merge-requests/${id}/reviews`, sourceSha ? { decision, sourceSha } : { decision });
  }

  mergeability(id: string) {
    return this.http.get<Mergeability>(`/api/merge-requests/${id}/mergeability`);
  }

  /** Without a method, the server applies the repository's default one. With the commit that was read, it merges no other. */
  merge(id: string, method?: MergeMethod, sourceSha?: string | null) {
    return this.http.post<MergeAttemptResult>(`/api/merge-requests/${id}/merge`, { ...(method && { method }), ...(sourceSha && { sourceSha }) });
  }

  close(id: string) {
    return this.http.post<void>(`/api/merge-requests/${id}/close`, {});
  }
}
