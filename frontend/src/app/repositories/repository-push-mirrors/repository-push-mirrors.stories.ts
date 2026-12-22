import type { Meta, StoryObj } from '@storybook/angular-vite';
import { applicationConfig, moduleMetadata } from '@storybook/angular-vite';
import { provideRouter } from '@angular/router';
import { expect, userEvent, waitFor } from 'storybook/test';
import { NEVER, of, throwError } from 'rxjs';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { RepositoryPushMirrors } from './repository-push-mirrors';
import { PushMirror, RepositorySettingsService } from '../repository-settings.service';
import { withFerrisgitIcons } from '../../shared/layout/page-story-helpers';
import { expectRows, expectSettingsLayout, fakeToast, inSettingsColumn, rendered } from '../../shared/layout/settings-story-helpers';

const hoursAgo = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();

const MIRRORS: PushMirror[] = [
  {
    id: 'm1',
    url: 'https://github.com/team/app.git',
    username: 'release-bot',
    hasPassword: true,
    branches: ['main'],
    tags: ['v*'],
    releasesOnly: false,
    forcePush: false,
    active: true,
    lastRunAt: hoursAgo(2),
    lastSuccessAt: hoursAgo(2),
    lastError: null,
    createdAt: '2026-11-01T00:00:00Z',
    updatedAt: '2026-11-01T00:00:00Z',
  },
  {
    id: 'm2',
    url: 'https://git.partner.example.com/vendors/acme/app-with-a-rather-long-path.git',
    username: 'acme',
    hasPassword: true,
    branches: ['main', 'release/*'],
    tags: ['v*'],
    releasesOnly: true,
    forcePush: false,
    active: true,
    lastRunAt: hoursAgo(26),
    lastSuccessAt: hoursAgo(200),
    lastError: 'the remote refused main (the remote has diverged: [rejected] (non-fast-forward))',
    createdAt: '2026-10-01T00:00:00Z',
    updatedAt: '2026-10-01T00:00:00Z',
  },
  {
    id: 'm3',
    url: 'https://backup.example.com/app.git',
    username: null,
    hasPassword: false,
    branches: ['*'],
    tags: ['*'],
    releasesOnly: false,
    forcePush: true,
    active: false,
    lastRunAt: null,
    lastSuccessAt: null,
    lastError: null,
    createdAt: '2026-09-01T00:00:00Z',
    updatedAt: '2026-09-01T00:00:00Z',
  },
];

function fakeSettings(overrides: Record<string, unknown> = {}) {
  return {
    listPushMirrors: () => of(MIRRORS),
    createPushMirror: () => of(MIRRORS[0]),
    updatePushMirror: () => of(MIRRORS[0]),
    deletePushMirror: () => of(undefined),
    syncPushMirror: () => of(MIRRORS[0]),
    ...overrides,
  };
}

const withService = (overrides: Record<string, unknown>) => moduleMetadata({ providers: [{ provide: RepositorySettingsService, useValue: fakeSettings(overrides) }] });

const meta: Meta<RepositoryPushMirrors> = {
  title: 'Repositories/Settings/RepositoryPushMirrors',
  component: RepositoryPushMirrors,
  tags: ['autodocs'],
  parameters: { layout: 'fullscreen' },
  decorators: [
    withFerrisgitIcons,
    applicationConfig({ providers: [provideRouter([])] }),
    moduleMetadata({
      providers: [
        { provide: RepositorySettingsService, useValue: fakeSettings() },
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
type Story = StoryObj<RepositoryPushMirrors>;

export const Populated: Story = {};

export const Empty: Story = {
  decorators: [withService({ listPushMirrors: () => of([]) })],
};

export const Loading: Story = {
  decorators: [withService({ listPushMirrors: () => NEVER })],
  play: async ({ canvasElement }) => {
    await rendered(canvasElement, 'gbt-skeleton-list [role="status"]');
  },
};

export const LoadFailed: Story = {
  decorators: [withService({ listPushMirrors: () => throwError(() => ({ status: 500 })) })],
};

export const EditDialog: Story = {
  play: async ({ canvasElement }) => {
    const edit = await rendered(canvasElement, 'button[aria-label^="Modifier le miroir"]');
    await userEvent.click(edit);
    const dialog = await waitFor(() => {
      const found = canvasElement.ownerDocument.querySelector('fg-push-mirror-form [role="dialog"]');
      if (!found) throw new Error('dialog not rendered yet');
      return found;
    });
    await expect(dialog.getAttribute('aria-label')).toBe('Modifier le miroir');
  },
};
