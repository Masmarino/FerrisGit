import type { Meta, StoryObj } from '@storybook/angular-vite';
import { applicationConfig, moduleMetadata } from '@storybook/angular-vite';
import { provideRouter } from '@angular/router';
import { expect, userEvent, waitFor } from 'storybook/test';
import { NEVER, of, throwError } from 'rxjs';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { RepositoryPipelineSchedules } from './repository-pipeline-schedules';
import { PipelineSchedule, RepositorySettingsService } from '../repository-settings.service';
import { MergeRequestsService } from '../../merge-requests/merge-requests.service';
import { withFerrisgitIcons } from '../../shared/layout/page-story-helpers';
import { expectRows, expectSettingsLayout, fakeToast, inSettingsColumn, rendered } from '../../shared/layout/settings-story-helpers';

const inHours = (hours: number) => new Date(Date.now() + hours * 3_600_000).toISOString();

const SCHEDULES: PipelineSchedule[] = [
  {
    id: 's1',
    description: 'Tests complets de la nuit',
    cron: '30 2 * * *',
    timezone: 'Europe/Paris',
    branch: 'main',
    variables: { SUITE: 'full' },
    active: true,
    owner: { id: 'u1', username: 'carol' },
    nextRunAt: inHours(14),
    lastRunAt: inHours(-10),
    lastError: null,
    lastPipeline: { id: 'p1', status: 'success' },
    createdAt: '2026-11-01T00:00:00Z',
    updatedAt: '2026-11-01T00:00:00Z',
  },
  {
    id: 's2',
    description: 'Audit des dépendances du lundi',
    cron: '0 6 * * MON',
    timezone: 'UTC',
    branch: 'release/2026-q4-with-a-rather-long-name',
    variables: {},
    active: true,
    owner: { id: 'u2', username: 'bob' },
    nextRunAt: inHours(70),
    lastRunAt: inHours(-98),
    lastError: "its owner can no longer start pipelines in this repository: a Maintainer has to save the schedule to take it over",
    lastPipeline: { id: 'p0', status: 'failed' },
    createdAt: '2026-10-01T00:00:00Z',
    updatedAt: '2026-10-01T00:00:00Z',
  },
  {
    id: 's3',
    description: 'Benchmarks',
    cron: '0 3 * * 0',
    timezone: 'Europe/Paris',
    branch: 'main',
    variables: {},
    active: false,
    owner: null,
    nextRunAt: null,
    lastRunAt: null,
    lastError: null,
    lastPipeline: null,
    createdAt: '2026-09-01T00:00:00Z',
    updatedAt: '2026-09-01T00:00:00Z',
  },
];

function fakeSettings(overrides: Record<string, unknown> = {}) {
  return {
    listPipelineSchedules: () => of(SCHEDULES),
    createPipelineSchedule: () => of(SCHEDULES[0]),
    updatePipelineSchedule: () => of(SCHEDULES[0]),
    deletePipelineSchedule: () => of(undefined),
    runPipelineSchedule: () => of({ id: 'p2' }),
    ...overrides,
  };
}

const fakeBranches = { listBranches: () => of([{ name: 'main', isDefault: true, tipSha: 'abc' }, { name: 'develop', isDefault: false, tipSha: 'abc' }]) };

const withService = (overrides: Record<string, unknown>) => moduleMetadata({ providers: [{ provide: RepositorySettingsService, useValue: fakeSettings(overrides) }] });

const meta: Meta<RepositoryPipelineSchedules> = {
  title: 'Repositories/Settings/RepositoryPipelineSchedules',
  component: RepositoryPipelineSchedules,
  tags: ['autodocs'],
  parameters: { layout: 'fullscreen' },
  decorators: [
    withFerrisgitIcons,
    applicationConfig({ providers: [provideRouter([])] }),
    moduleMetadata({
      providers: [
        { provide: RepositorySettingsService, useValue: fakeSettings() },
        { provide: MergeRequestsService, useValue: fakeBranches },
        { provide: GbtToastService, useValue: fakeToast },
      ],
    }),
    inSettingsColumn,
  ],
  args: { repositoryId: 'repo-1' },
  play: async ({ canvasElement }) => {
    await rendered(canvasElement, 'gbt-card');
    await expectSettingsLayout(canvasElement);
    await expectRows(canvasElement);
  },
};

export default meta;
type Story = StoryObj<RepositoryPipelineSchedules>;

export const Populated: Story = {};

export const Empty: Story = {
  decorators: [withService({ listPipelineSchedules: () => of([]) })],
};

export const Loading: Story = {
  decorators: [withService({ listPipelineSchedules: () => NEVER })],
  play: async ({ canvasElement }) => {
    await rendered(canvasElement, 'gbt-skeleton-list [role="status"]');
    await expect(canvasElement.querySelector('gbt-skeleton-list [role="status"]')?.textContent?.trim()).toBe('Chargement des programmations…');
  },
};

export const LoadFailed: Story = {
  decorators: [withService({ listPipelineSchedules: () => throwError(() => ({ status: 500 })) })],
};

export const CreateDialog: Story = {
  play: async ({ canvasElement }) => {
    const button = await rendered(canvasElement, 'gbt-card gbt-button[card-header-actions] button');
    await userEvent.click(button);
    const dialog = await waitFor(() => {
      const found = canvasElement.ownerDocument.querySelector('fg-pipeline-schedule-form [role="dialog"]');
      if (!found) throw new Error('dialog not rendered yet');
      return found;
    });
    await expect(dialog.getAttribute('aria-label')).toBe('Nouvelle programmation');
  },
};
