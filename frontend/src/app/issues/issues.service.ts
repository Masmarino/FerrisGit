import { HttpClient } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';
import { defaultIfEmpty, forkJoin, map } from 'rxjs';
import { Label } from '../labels/labels.service';
import { UserRef } from '../shared/user-ref';
import { allPages } from '../shared/all-pages';
import type { IssueFieldValues, IssueType, IssueTypeRef } from './issue-types/issue-types.service';

export interface Issue {
  id: string;
  number: number;
  authorId: string;
  assigneeId: string | null;
  title: string;
  description: string;
  status: 'todo' | 'in_progress' | 'in_review' | 'done';
  /** The key of its type. */
  kind: string;
  type: IssueTypeRef;
  parentIssueId: string | null;
  /** One level above: the epic of an issue, the issue of a sub-task. */
  parent: { number: number; title: string } | null;
  /** Null when no issue is under this one. */
  childProgress: { total: number; closed: number } | null;
  /** The values of the fields of its type. */
  fields: IssueFieldValues;
  createdAt: string;
  closedAt: string | null;
  milestoneId: string | null;
  labels: Label[];
  author: UserRef | null;
  /** Null when unassigned, or when the assignee no longer resolves. */
  assignee: UserRef | null;
  commentCount: number;
}

/** What a form sends. On an edit, a parent or fields left out stay as they are. */
export interface IssueChanges {
  title: string;
  description: string;
  /** Left out of a new issue, it takes the default type. */
  kind?: string;
  parentNumber?: number | null;
  fields?: IssueFieldValues;
}

export interface IssueComment {
  id: string;
  authorId: string;
  author: UserRef | null;
  body: string;
  createdAt: string;
}

/** Closed is the API's `done` status. The backend always sets `closedAt` with it and clears it on reopen. */
export function isClosed(issue: Pick<Issue, 'status' | 'closedAt'>): boolean {
  return issue.status === 'done' || issue.closedAt !== null;
}

@Injectable({ providedIn: 'root' })
export class IssuesService {
  private http = inject(HttpClient);

  private issueUrl(repositoryId: string, number: number): string {
    return `/api/repositories/${repositoryId}/issues/${number}`;
  }

  list(repositoryId: string, filters: { labelIds?: string[]; milestoneId?: string; kind?: string; parent?: number } = {}) {
    const params: Record<string, string> = {};
    if (filters.labelIds?.length) {
      params['labelIds'] = filters.labelIds.join(',');
    }
    if (filters.milestoneId) {
      params['milestoneId'] = filters.milestoneId;
    }
    if (filters.kind) {
      params['kind'] = filters.kind;
    }
    if (filters.parent) {
      params['parent'] = String(filters.parent);
    }
    return allPages((page) =>
      this.http.get<Issue[]>(`/api/repositories/${repositoryId}/issues`, { params: page > 1 ? { ...params, page } : params }),
    );
  }

  /** The open issues of these types, newest first: those an issue can go under. */
  listOpenOf(repositoryId: string, types: readonly IssueType[]) {
    return forkJoin(types.map((type) => this.list(repositoryId, { kind: type.key }))).pipe(
      defaultIfEmpty([]),
      map((lists) =>
        lists
          .flat()
          .filter((issue) => !isClosed(issue))
          .sort((a, b) => b.number - a.number),
      ),
    );
  }

  create(repositoryId: string, issue: IssueChanges) {
    return this.http.post<Issue>(`/api/repositories/${repositoryId}/issues`, issue);
  }

  setParent(repositoryId: string, number: number, parentNumber: number | null) {
    return this.http.put<Issue>(`${this.issueUrl(repositoryId, number)}/parent`, { parentNumber });
  }

  detail(repositoryId: string, number: number) {
    return this.http.get<Issue>(this.issueUrl(repositoryId, number));
  }

  update(repositoryId: string, number: number, changes: IssueChanges & { kind: string; milestoneId: string | null }) {
    return this.http.patch<Issue>(this.issueUrl(repositoryId, number), changes);
  }

  updateStatus(repositoryId: string, number: number, status: string) {
    return this.http.patch<Issue>(`${this.issueUrl(repositoryId, number)}/status`, { status });
  }

  assign(repositoryId: string, number: number, assigneeId: string | null) {
    return this.http.post<Issue>(`${this.issueUrl(repositoryId, number)}/assign`, { assigneeId });
  }

  close(repositoryId: string, number: number) {
    return this.http.post<Issue>(`${this.issueUrl(repositoryId, number)}/close`, {});
  }

  reopen(repositoryId: string, number: number) {
    return this.http.post<Issue>(`${this.issueUrl(repositoryId, number)}/reopen`, {});
  }

  listComments(repositoryId: string, number: number) {
    return this.http.get<IssueComment[]>(`${this.issueUrl(repositoryId, number)}/comments`);
  }

  addComment(repositoryId: string, number: number, body: string) {
    return this.http.post<IssueComment>(`${this.issueUrl(repositoryId, number)}/comments`, { body });
  }
}
