import { signal } from '@angular/core';
import type { Meta, StoryObj } from '@storybook/angular-vite';
import { moduleMetadata } from '@storybook/angular-vite';
import { expect, userEvent, waitFor, within } from 'storybook/test';
import { NEVER, of, throwError } from 'rxjs';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { SettingsService } from '../../settings/settings.service';
import { daysAgo, hoursAgo, minutesAgo, withFerrisgitIcons } from '../../shared/layout/page-story-helpers';
import { expectRows, expectSettingsLayout, fakeToast, inSettingsColumn, rendered } from '../../shared/layout/settings-story-helpers';
import { RunnersService, RunnerSummary, ScopedRunners } from '../runners.service';
import { ScopedRunnersSection } from './scoped-runners';

const RUNNERS: RunnerSummary[] = [
  { id: 'r1', name: 'mac-mini', tags: ['macos', 'arm64'], executor: 'host', lastHeartbeatAt: minutesAgo(0), createdAt: daysAgo(12) },
  { id: 'r2', name: 'runner-de-la-salle-serveur-du-deuxième-étage', tags: ['docker', 'linux', 'x86_64', 'nightly'], lastHeartbeatAt: hoursAgo(5), createdAt: daysAgo(40) },
  { id: 'r3', name: 'gpu-box', tags: [], lastHeartbeatAt: null, createdAt: minutesAgo(20) },
];

const LOADED: ScopedRunners = { registrationTokenConfigured: true, ownRunnersOnly: false, runners: RUNNERS };

function fakeRunners(data: ScopedRunners, overrides: Record<string, unknown> = {}) {
  return {
    listIn: () => of(data),
    register: (_scope: unknown, name: string, tags: string[]) => of({ id: 'new', name, tags, token: 'fgr_7f3c9a1e5b2d4c8f9a0b1c2d3e4f5a6b7c8d9e0f' }),
    rename: () => of(RUNNERS[0]),
    revoke: () => of(undefined),
    newRegistrationToken: () => of({ token: 'fgrt_1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b' }),
    removeRegistrationToken: () => of(undefined),
    setOwnRunnersOnly: () => of(undefined),
    ...overrides,
  };
}

const withData = (data: ScopedRunners, overrides: Record<string, unknown> = {}) =>
  moduleMetadata({ providers: [{ provide: RunnersService, useValue: fakeRunners(data, overrides) }] });
const withEngine = (executionEngine: string) =>
  moduleMetadata({ providers: [{ provide: SettingsService, useValue: { publicSettings: signal({ executionEngine, dockerInJobs: false }) } }] });

const meta: Meta<ScopedRunnersSection> = {
  title: 'Runners/ScopedRunners',
  component: ScopedRunnersSection,
  tags: ['autodocs'],
  parameters: { layout: 'fullscreen' },
  args: { scope: { kind: 'repository', id: 'repo-1' } },
  decorators: [
    withFerrisgitIcons,
    withEngine('docker-runners'),
    withData(LOADED),
    moduleMetadata({ providers: [{ provide: GbtToastService, useValue: fakeToast }] }),
    inSettingsColumn,
  ],
};
export default meta;
type Story = StoryObj<ScopedRunnersSection>;

export const Default: Story = {
  play: async ({ canvasElement }) => {
    await rendered(canvasElement, 'gbt-list-row');
    await expectSettingsLayout(canvasElement);
    await expectRows(canvasElement);
  },
};

/** A group or a user has no instance runners to refuse. */
export const OfAUser: Story = {
  args: { scope: { kind: 'user' } },
  decorators: [withData({ registrationTokenConfigured: false, runners: RUNNERS.slice(0, 1) })],
};

export const Empty: Story = {
  decorators: [withData({ registrationTokenConfigured: false, ownRunnersOnly: false, runners: [] })],
};

export const Loading: Story = { decorators: [withData(LOADED, { listIn: () => NEVER })] };

export const LoadFailed: Story = { decorators: [withData(LOADED, { listIn: () => throwError(() => new Error('down')) })] };

export const OnKubernetes: Story = { decorators: [withEngine('kubernetes')] };

export const WithBothEngines: Story = { decorators: [withEngine('kubernetes-and-runners')] };

export const TokenRevealed: Story = {
  play: async ({ canvasElement }) => {
    await rendered(canvasElement, 'gbt-list-row');
    await userEvent.click(within(canvasElement).getByRole('button', { name: 'Remplacer le jeton' }));
    const dialog = within(canvasElement.ownerDocument.body);
    const confirm = await waitFor(() => dialog.getAllByRole('button', { name: 'Remplacer le jeton' }).at(-1)!);
    await userEvent.click(confirm);
    await waitFor(() => expect(canvasElement.querySelector('fg-runner-token')).not.toBeNull());
  },
};

export const RenameOpen: Story = {
  play: async ({ canvasElement }) => {
    await rendered(canvasElement, 'gbt-list-row');
    await userEvent.click(within(canvasElement).getByRole('button', { name: 'Renommer le runner mac-mini' }));
  },
};
