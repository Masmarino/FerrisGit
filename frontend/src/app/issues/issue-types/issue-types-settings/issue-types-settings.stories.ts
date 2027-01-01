import type { Meta, StoryObj } from '@storybook/angular-vite';
import { moduleMetadata } from '@storybook/angular-vite';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { NEVER, of, throwError } from 'rxjs';
import { expect, userEvent, waitFor } from 'storybook/test';
import { withFerrisgitIcons } from '../../../shared/layout/page-story-helpers';
import { expectSettingsLayout, fakeToast, inSettingsColumn, rendered } from '../../../shared/layout/settings-story-helpers';
import { BUILT_IN_TYPES, INCIDENT, issueType } from '../../issue-type-fixtures';
import { IssueType, IssueTypesService } from '../issue-types.service';
import { IssueTypesSettings } from './issue-types-settings';

const counted = (types: IssueType[]) => types.map((type, index) => ({ ...type, issueCount: type.issueCount || (index * 7) % 12 }));

const TYPES: IssueType[] = counted([
  ...BUILT_IN_TYPES.filter((type) => type.key !== 'bug'),
  issueType('bug', { name: 'Défaut', description: 'Quelque chose ne marche pas comme prévu', icon: 'bug', color: '#dc2626', redefines: true }),
  INCIDENT,
  issueType('request', { name: 'Demande', icon: 'mail', color: '#ca8a04', origin: 'group', own: false, enabled: false }),
  issueType('campaign', {
    name: 'Campagne de mesures sur toutes les stations du littoral',
    description: 'Un trimestre de relevés, du matériel à la publication',
    icon: 'calendar',
    color: '#16a34a',
    level: 'epic',
  }),
]);

const withService = (overrides: Record<string, unknown> = {}) =>
  moduleMetadata({
    providers: [{ provide: IssueTypesService, useValue: { list: () => of(TYPES), setScheme: () => of(TYPES), resetScheme: () => of(TYPES), create: () => of(TYPES), update: () => of(TYPES), delete: () => of(TYPES), ...overrides } }],
  });

const meta: Meta<IssueTypesSettings> = {
  title: 'Issues/IssueTypesSettings',
  component: IssueTypesSettings,
  tags: ['autodocs'],
  parameters: { layout: 'fullscreen' },
  decorators: [withFerrisgitIcons, moduleMetadata({ providers: [{ provide: GbtToastService, useValue: fakeToast }] }), inSettingsColumn],
  args: { owner: { kind: 'repository', id: 'repo-1' } },
};

export default meta;
type Story = StoryObj<IssueTypesSettings>;

export const Populated: Story = {
  decorators: [withService()],
  play: async ({ canvasElement }) => {
    await rendered(canvasElement, '.issue-types__row');
    await expectSettingsLayout(canvasElement);
  },
};

export const Phone: Story = { ...Populated, globals: { viewport: { value: 'mobile1', isRotated: false } } };

export const Group: Story = { ...Populated, args: { owner: { kind: 'group', id: 'g1' } } };

export const Loading: Story = { decorators: [withService({ list: () => NEVER })] };

export const LoadError: Story = { decorators: [withService({ list: () => throwError(() => new Error('500')) })] };

async function press(canvasElement: HTMLElement, label: string): Promise<HTMLElement> {
  const button = await rendered<HTMLButtonElement>(canvasElement, `button[aria-label="${label}"]`);
  await userEvent.click(button);
  return waitFor(() => {
    const opened = canvasElement.ownerDocument.querySelector<HTMLElement>('[role="dialog"], [role="menu"]');
    if (!opened) throw new Error('nothing open yet');
    return opened;
  });
}

export const Editing: Story = {
  decorators: [withService()],
  play: async ({ canvasElement }) => {
    const dialog = await press(canvasElement, 'Modifier le type Incident');
    await waitFor(() => expect(dialog.querySelector('.ProseMirror')).not.toBeNull());
    await expect(dialog.scrollWidth, 'nothing wider than the dialog').toBeLessThanOrEqual(dialog.clientWidth);
  },
};

export const EditingOnAPhone: Story = { ...Editing, globals: { viewport: { value: 'mobile1', isRotated: false } } };

export const Deleting: Story = {
  decorators: [withService()],
  play: async ({ canvasElement }) => {
    const menu = await press(canvasElement, 'Actions du type Incident');
    await userEvent.click(Array.from(menu.querySelectorAll<HTMLElement>('[role="menuitem"]')).find((item) => item.textContent?.trim() === 'Supprimer')!);
    await waitFor(() => expect(canvasElement.ownerDocument.querySelector('[role="dialog"] .issue-types__replacement')).not.toBeNull());
  },
};
