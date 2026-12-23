import type { Meta, StoryObj } from '@storybook/angular-vite';
import { applicationConfig, moduleMetadata } from '@storybook/angular-vite';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { NEVER, of, throwError } from 'rxjs';
import { atPhoneWidth, daysAgo, hoursAgo, inDarkTheme, inShellContentArea, minutesAgo, withFerrisgitIcons } from '../../shared/layout/page-story-helpers';
import { fakeToast } from '../../shared/layout/settings-story-helpers';
import { PageTitleService } from '../../shell/page-title.service';
import { AdminAuditService, AuditEvent, AuditLogPage } from '../admin-audit.service';
import { AdminAuditLog } from './admin-audit-log';

const ADMIN = { id: 'u1', username: 'camille', deleted: false };
const JULIEN = { id: 'u2', username: 'julien', deleted: false };
const GONE = { id: 'u3', username: 'bastien', deleted: true };

const event = (id: number, type: string, occurredAt: string, rest: Partial<AuditEvent>): AuditEvent => ({
  id,
  type,
  occurredAt,
  actor: null,
  user: null,
  typedUsername: null,
  repositories: [],
  tokenId: null,
  ...rest,
});

const EVENTS: AuditEvent[] = [
  event(12, 'LoginSucceeded', minutesAgo(4), { actor: ADMIN, user: ADMIN }),
  event(11, 'LoginFailed', minutesAgo(9), { typedUsername: 'root' }),
  event(10, 'LoginFailed', minutesAgo(9), { typedUsername: `=HYPERLINK("https://exemple.fr/${'long'.repeat(24)}")` }),
  event(9, 'LoginFailed', minutesAgo(31), { user: JULIEN, typedUsername: 'julien' }),
  event(8, 'GitAccessDenied', hoursAgo(2), { typedUsername: 'julien', repositories: ['infrastructure'] }),
  event(7, 'MfaResetByAdmin', hoursAgo(5), { actor: ADMIN, user: JULIEN }),
  event(6, 'UserDeletedByAdmin', daysAgo(1), { actor: ADMIN, user: GONE, repositories: ['notes', 'site-perso'] }),
  event(5, 'AdminGranted', daysAgo(2), { actor: ADMIN, user: JULIEN }),
  event(4, 'AccessTokenCreated', daysAgo(3), { actor: JULIEN, user: JULIEN }),
  event(3, 'MfaDisabled', daysAgo(8), { actor: JULIEN, user: JULIEN }),
  event(2, 'PasskeyAdded', daysAgo(8), { actor: JULIEN, user: JULIEN }),
  event(1, 'LoginSucceeded', daysAgo(40), { actor: GONE, user: GONE }),
];

const page = (items: AuditEvent[], total = items.length): AuditLogPage => ({ items, total, page: 1, perPage: 50 });
const withLog = (list: () => unknown) => moduleMetadata({ providers: [{ provide: AdminAuditService, useValue: { list, export: () => NEVER } }] });
const withAddress = (params: Record<string, string>) => moduleMetadata({ providers: [{ provide: ActivatedRoute, useValue: { queryParamMap: of(convertToParamMap(params)) } }] });

const meta: Meta<AdminAuditLog> = {
  title: 'Admin/AdminAuditLog',
  component: AdminAuditLog,
  tags: ['autodocs'],
  parameters: { layout: 'fullscreen' },
  decorators: [
    withFerrisgitIcons,
    applicationConfig({ providers: [provideRouter([])] }),
    withLog(() => of(page(EVENTS, 1284))),
    withAddress({}),
    moduleMetadata({
      providers: [
        { provide: PageTitleService, useValue: { set: () => {} } },
        { provide: GbtToastService, useValue: fakeToast },
      ],
    }),
    inShellContentArea,
  ],
};

export default meta;
type Story = StoryObj<AdminAuditLog>;

export const Populated: Story = {};

export const Dark: Story = { decorators: [inDarkTheme] };

export const Phone: Story = { decorators: [atPhoneWidth] };

export const Filtered: Story = {
  decorators: [
    withLog(() => of(page(EVENTS.filter((e) => e.type === 'LoginFailed')))),
    withAddress({ q: 'julien', type: 'LoginFailed,MfaVerificationFailed', from: '2026-12-01', to: '2026-12-23' }),
  ],
};

export const NoMatch: Story = { decorators: [withLog(() => of(page([]))), withAddress({ q: 'personne' })] };

export const Empty: Story = { decorators: [withLog(() => of(page([])))] };

export const Loading: Story = { decorators: [withLog(() => NEVER)] };

export const Failed: Story = { decorators: [withLog(() => throwError(() => new Error('500')))] };
