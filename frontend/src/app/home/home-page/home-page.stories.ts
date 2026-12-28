import type { Meta, StoryObj } from '@storybook/angular-vite';
import { applicationConfig, moduleMetadata } from '@storybook/angular-vite';
import { expect, waitFor } from 'storybook/test';
import { provideRouter, withDisabledInitialNavigation } from '@angular/router';
import { NEVER, Observable, of, throwError } from 'rxjs';
import { HomePage } from './home-page';
import { DashboardProject, DashboardResponse, DashboardService } from '../dashboard.service';
import { dashboardIssue, dashboardMergeRequest, EMPTY_DASHBOARD, waitingJob } from '../testing';
import { Notification } from '../../notifications/notifications.service';
import { provideFerrisgitIcons } from '../../shared/register-icons';
import { daysAgo, hoursAgo, inShellContentArea, minutesAgo } from '../../shared/layout/page-story-helpers';

let nextId = 0;
function notification(fields: Partial<Notification> & Pick<Notification, 'kind'>): Notification {
  return {
    id: `n-${++nextId}`,
    repositoryOwner: 'florian',
    repositoryName: 'ferrisgit',
    actorUsername: 'alice',
    mergeRequestId: null,
    mergeRequestTitle: null,
    pipelineId: null,
    commitSha: null,
    role: null,
    issueId: null,
    issueNumber: null,
    issueTitle: null,
    read: true,
    createdAt: hoursAgo(3),
    ...fields,
  };
}

const ACTIVITY: Notification[] = [
  notification({ kind: 'merge_request_approved', mergeRequestId: 'mr-a', mergeRequestTitle: 'Refonte de la page d’accueil', read: false, createdAt: minutesAgo(12) }),
  notification({ kind: 'issue_assigned', actorUsername: 'bastien', issueId: 'i-a', issueNumber: 42, read: false, createdAt: hoursAgo(2) }),
  notification({ kind: 'pipeline_failed', actorUsername: null, pipelineId: 'p-1', commitSha: '9f3c2a17d0b4e5f6', createdAt: hoursAgo(5) }),
  notification({ kind: 'merge_request_commented', actorUsername: 'bastien', mergeRequestId: 'mr-b', mergeRequestTitle: 'Découper le lecteur gix par module', createdAt: daysAgo(1) }),
  notification({ kind: 'collaborator_added', repositoryOwner: 'plateforme', repositoryName: 'runner', role: 'developer', createdAt: daysAgo(3) }),
  notification({ kind: 'issue_closed', issueId: 'i-b', issueNumber: 7, createdAt: daysAgo(6) }),
];

const POPULATED: DashboardResponse = {
  assignedIssues: [dashboardIssue({ number: 5, title: 'Choisir son lieu favori' })],
  authoredIssues: [dashboardIssue({ number: 1, title: 'Le vent n’est pas affiché la nuit', assignee: { id: 'u-noa', username: 'noa' } })],
  authoredMergeRequests: [dashboardMergeRequest({ id: 'mr-3', title: 'Corriger les accents' })],
  mergeRequestsToReview: [
    dashboardMergeRequest({ id: 'mr-1', title: 'Afficher le vent en nœuds', mergeable: true, approvedBy: ['ines'] }),
    dashboardMergeRequest({ id: 'mr-2', title: 'Écrire le cache sur le disque', author: { id: 'u-sacha', username: 'sacha' }, changes: { files: 3, additions: 90, deletions: 6 } }),
  ],
  waitingJobs: [waitingJob()],
  activity: ACTIVITY,
};

const LONG: DashboardResponse = {
  ...POPULATED,
  assignedIssues: Array.from({ length: 20 }, (_, i) => dashboardIssue({ number: 100 + i, title: `Quand un runner Kubernetes redémarre pendant un job, la pipeline n° ${i + 1} reste « en cours » et bloque les suivantes` })),
  mergeRequestsToReview: [
    dashboardMergeRequest({
      id: 'mr-long',
      title: 'Remplacer toutes les confirmations natives par la modale de confirmation partagée du design system Gabarit',
      repository: { id: 'r-long', name: 'infrastructure', path: ['organisation-avec-un-nom-tres-long', 'equipe-plateforme', 'infrastructure-des-runners-kubernetes'] },
      mergeable: true,
      approvedBy: ['utilisateur-avec-un-identifiant-particulierement-long', 'ines'],
    }),
  ],
};

const project = (name: string, days: number[], fields: Partial<DashboardProject> = {}): DashboardProject => ({
  repository: { id: name, name, path: ['atelier', name] },
  starred: false,
  days: Array.from({ length: 14 }, (_, i) => days.includes(i)),
  lastCommitAt: hoursAgo(3),
  openMergeRequests: 0,
  ...fields,
});
const PROJECTS = [project('meteo', [0, 1, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13], { openMergeRequests: 3 }), project('site', [1, 4, 8, 12]), project('notes', [0], { lastCommitAt: daysAgo(12) })];

function withDashboard(response$: Observable<DashboardResponse>, projects = PROJECTS) {
  return moduleMetadata({ providers: [{ provide: DashboardService, useValue: { get: () => response$, projects: () => of(projects) } satisfies Pick<DashboardService, 'get' | 'projects'> }] });
}

async function expectNoOverflow({ canvasElement }: { canvasElement: HTMLElement }) {
  await waitFor(() => expect(canvasElement.querySelector('h1')).not.toBeNull());
  const page = canvasElement.ownerDocument.documentElement;
  await expect(page.scrollWidth).toBeLessThanOrEqual(page.clientWidth + 1);
}

const meta: Meta<HomePage> = {
  title: 'Home/HomePage',
  component: HomePage,
  tags: ['autodocs'],
  parameters: { layout: 'fullscreen' },
  decorators: [applicationConfig({ providers: [provideRouter([], withDisabledInitialNavigation()), provideFerrisgitIcons()] }), inShellContentArea],
};

export default meta;
type Story = StoryObj<HomePage>;

export const Populated: Story = { decorators: [withDashboard(of(POPULATED))], play: expectNoOverflow };

export const LongTitles: Story = { decorators: [withDashboard(of(LONG))], play: expectNoOverflow };

export const NothingToDo: Story = { decorators: [withDashboard(of(EMPTY_DASHBOARD))] };

export const NewAccount: Story = { decorators: [withDashboard(of(EMPTY_DASHBOARD), [])] };

export const Loading: Story = { decorators: [withDashboard(NEVER, [])] };

export const LoadFailed: Story = { decorators: [withDashboard(throwError(() => new Error('500')), [])] };
