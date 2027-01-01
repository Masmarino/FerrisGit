import { typeRef } from '../issues/issue-type-fixtures';
import { DashboardIssue, DashboardMergeRequest, DashboardResponse, WaitingJob } from './dashboard.service';

const repository = { id: 'r1', name: 'meteo', path: ['atelier', 'meteo'] };

export const EMPTY_DASHBOARD: DashboardResponse = { assignedIssues: [], authoredIssues: [], authoredMergeRequests: [], mergeRequestsToReview: [], waitingJobs: [], activity: [] };

export function dashboardMergeRequest(fields: Partial<DashboardMergeRequest> & Pick<DashboardMergeRequest, 'id'>): DashboardMergeRequest {
  return {
    title: `Demande ${fields.id}`,
    status: 'open',
    sourceBranch: 'vent',
    targetBranch: 'main',
    createdAt: '2026-12-20T10:00:00Z',
    repository,
    author: { id: 'u-noa', username: 'noa' },
    pipeline: { id: 'p1', status: 'success' },
    approvedBy: [],
    changesRequestedBy: [],
    mergeable: false,
    canMerge: true,
    changes: { files: 2, additions: 9, deletions: 4 },
    ...fields,
  };
}

export function dashboardIssue(fields: Partial<DashboardIssue> & Pick<DashboardIssue, 'number'>): DashboardIssue {
  return { id: `i${fields.number}`, title: `Ticket ${fields.number}`, status: 'todo', kind: 'task', type: typeRef(fields.kind ?? 'task'), createdAt: '2026-12-20T10:00:00Z', repository, assignee: null, ...fields };
}

export function waitingJob(fields: Partial<WaitingJob> = {}): WaitingJob {
  return { id: 'j1', name: 'deploy', pipelineId: 'p9', refName: 'main', pipelineFinishedAt: '2026-12-28T10:00:00Z', repository, ...fields };
}
