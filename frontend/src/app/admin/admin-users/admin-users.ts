import { afterNextRender, Component, computed, ElementRef, inject, Injector, OnInit, signal, viewChild } from '@angular/core';
import { RouterLink } from '@angular/router';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { ListCard, ListCardState } from '@masmarino/gabarit/list-card';
import { ListRow } from '@masmarino/gabarit/list-row';
import { createListToolbarState, ListToolbar, ListToolbarSortOption } from '@masmarino/gabarit/list-toolbar';
import { Menu, MenuItem } from '@masmarino/gabarit/menu';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { Panel } from '@masmarino/gabarit/panel';
import { SegmentedControl, SegmentedControlOption } from '@masmarino/gabarit/segmented-control';
import { Spinner } from '@masmarino/gabarit/spinner';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { UserChip } from '@masmarino/gabarit/user-chip';
import { AdminUser, AdminUsersService } from '../admin-users.service';
import { MeService } from '../../shell/me.service';
import { PageTitleService } from '../../shell/page-title.service';
import { AccountActionDialog } from './account-action-dialog';
import { AccountActions } from './account-actions';
import { LinkMailFailed } from './link-mail-failed/link-mail-failed';
import { InviteUserModal } from './invite-user-modal/invite-user-modal';
import { RowDate, rowDate } from '../row-date';
import { accountGone, accountState, adminAction, mfaPresentation, Presentation, SUPER_ADMIN } from './admin-user-presentation';
import { activeLocale, t, tn } from '../../shared/i18n/translator';
import { TranslocoPipe } from '@jsverse/transloco';
import { PersonHue } from '../../shared/person/person-hue';

type UsersFilter = 'all' | 'pending';
type SortKey = 'createdAt' | 'username';
type LoadState = 'loading' | 'loaded' | 'failed';

const SORT_OPTIONS: ListToolbarSortOption<SortKey>[] = [
  { value: 'createdAt', get label() { return t('common.createdAt'); } },
  { value: 'username', get label() { return t('common.username'); } },
];

interface UserRow {
  user: AdminUser;
  isSelf: boolean;
  state: Presentation;
  mfa: Presentation | null;
  created: RowDate;
  expiry: RowDate | null;
  canResend: boolean;
  canReset: boolean;
  /** Not offered for your own account, the server refuses it. */
  canResetPassword: boolean;
  adminAction: { label: string; icon: string };
  menuLabel: string;
  /** Null for the signed-in administrator's own account. */
  link: string[] | null;
  busy: string | null;
}

/**
 * Resetting your own two-factor ends your session (the server invalidates every session of the account), so the page
 * warns first and signs you out afterwards. Your own password is never offered for reset, the server refuses it.
 */
@Component({
  selector: 'fg-admin-users',
  standalone: true,
  imports: [
    PersonHue,
    TranslocoPipe,
    RouterLink,
    PageHeader,
    PageLayout,
    Panel,
    ListRow,
    UserChip,
    AccountActionDialog,
    LinkMailFailed,
    InviteUserModal,
    Badge,
    Button,
    ListCard,
    ListToolbar,
    Menu,
    MenuItem,
    SegmentedControl,
    Spinner,
  ],
  templateUrl: './admin-users.html',
  styleUrl: './admin-users.scss',
})
export class AdminUsers implements OnInit {
  private users = inject(AdminUsersService);
  private pageTitle = inject(PageTitleService);
  private toast = inject(GbtToastService);
  private me = inject(MeService);
  private host = inject<ElementRef<HTMLElement>>(ElementRef);
  private injector = inject(Injector);

  protected list = signal<AdminUser[]>([]);
  private mailFailedAlert = viewChild(LinkMailFailed);
  readonly accounts = new AccountActions({
    mailAlert: this.mailFailedAlert,
    patch: (id, patch) => this.list.update((list) => list.map((item) => (item.id === id ? { ...item, ...patch } : item))),
    reload: () => this.refresh(),
    focusActions: (id) => this.focusRowAction(id),
    gone: (action, id) => {
      // A refresh takes the row away. The other two actions only say that they failed.
      if (action === 'resend' || action === 'mfa') {
        return false;
      }
      this.focusRowAction(id);
      this.toast.show(accountGone(), 'error');
      this.refresh();
      return true;
    },
  });
  protected loadState = signal<LoadState>('loading');
  protected cardState = computed<ListCardState>(() =>
    this.loadState() === 'loading' ? 'loading' : this.loadState() === 'failed' ? 'failed' : this.list().length === 0 ? 'empty' : 'ready',
  );

  protected filter = signal<UsersFilter>('all');
  private pendingUsers = computed(() => this.list().filter((user) => user.state === 'invited'));
  private filtered = computed(() => (this.filter() === 'pending' ? this.pendingUsers() : this.list()));
  protected searchSort = createListToolbarState<SortKey>({ sortOptions: SORT_OPTIONS, defaultSort: 'createdAt' });
  protected search = this.searchSort.search;
  protected sortValue = this.searchSort.sortValue;
  protected direction = this.searchSort.direction;
  protected readonly sortOptions = SORT_OPTIONS;
  private filteredUsers = this.searchSort.filtered(() => this.filtered(), {
    text: (user) => [user.username, user.email],
    sortBy: { username: (user) => user.username, createdAt: (user) => user.createdAt },
    locale: activeLocale(),
  });

  /** Shown from the first paint so the layout doesn't shift when the list arrives. */
  protected toolbarShown = computed(() => this.loadState() !== 'loaded' || this.list().length > 0);
  protected toolbarActive = computed(() => this.loadState() === 'loaded');

  protected filterOptions = computed<SegmentedControlOption<UsersFilter>[]>(() => [
    { value: 'all', label: t('admin.users.all', { count: this.list().length }) },
    { value: 'pending', label: t('admin.users.pendingFilter', { count: this.pendingUsers().length }) },
  ]);

  protected summary = computed(() => {
    const total = this.list().length;
    if (total === 0) {
      return null;
    }
    const pending = this.pendingUsers().length;
    const accounts = tn('admin.users.accounts', total);
    return pending > 0 ? tn('admin.users.withPending', pending, { accounts }) : accounts;
  });

  protected rows = computed<UserRow[]>(() => {
    const now = new Date();
    const selfId = this.me.id();
    const busy = this.accounts.busy();
    return this.filteredUsers().map((user) => this.toRow(user, user.id === selfId, busy.get(user.id) ?? null, now));
  });

  private toRow(user: AdminUser, isSelf: boolean, busy: string | null, now: Date): UserRow {
    const invited = user.state === 'invited';
    const { state, expiry } = accountState(user, now);
    return {
      user,
      isSelf,
      state,
      mfa: mfaPresentation(user),
      created: rowDate(user.createdAt, now),
      expiry,
      canResend: invited,
      canReset: !invited && user.mfaEnabled,
      canResetPassword: !invited && !isSelf,
      adminAction: adminAction(user.isAdmin),
      menuLabel: t('admin.users.actionsFor', { name: user.username }),
      link: isSelf ? null : ['/admin/users', user.id],
      busy,
    };
  }

  protected readonly superAdmin = SUPER_ADMIN;

  protected hasNoResults = computed(() => this.rows().length === 0);
  protected noResultsText = computed(() => {
    if (this.search().trim() !== '') {
      return this.filter() === 'pending' ? t('admin.users.noPendingMatch') : t('admin.users.noUserMatch');
    }
    return this.filter() === 'pending' ? t('admin.users.noPending') : t('admin.users.noUserMatch');
  });

  protected inviteOpen = signal(false);

  constructor() {
    // Newest first: a fresh invitation is what an administrator comes back to.
    this.direction.set('desc');
  }

  ngOnInit(): void {
    this.pageTitle.set(t('nav.users'));
    this.refresh();
  }

  refresh(): void {
    this.users.list().subscribe({
      next: (list) => {
        this.list.set(list);
        this.loadState.set('loaded');
      },
      error: () => {
        // A failed reload keeps the list and shows a toast; a failed first load shows the card's alert.
        if (this.loadState() !== 'loaded') {
          this.loadState.set('failed');
          return;
        }
        this.toast.show(t('admin.users.loadFailedToast'), 'error');
      },
    });
  }

  protected retryLoad(): void {
    this.loadState.set('loading');
    this.refresh();
  }

  protected openInvite(): void {
    this.inviteOpen.set(true);
  }

  protected closeInvite(): void {
    this.inviteOpen.set(false);
    // The dialog gives focus back to its opener. If that was the empty state's button, now gone, the header button gets it.
    afterNextRender(
      () => {
        const active = document.activeElement;
        if (!active || active === document.body) {
          this.host.nativeElement.querySelector<HTMLElement>('.admin-users__invite button')?.focus();
        }
      },
      { injector: this.injector },
    );
  }

  protected onInvited(): void {
    this.refresh();
  }

  /** Puts focus back after render: the menu closed or became the spinner, and took the focus with it. */
  private focusRowAction(userId: string): void {
    afterNextRender(
      () => {
        const row = Array.from(this.host.nativeElement.querySelectorAll<HTMLElement>('li[data-user-id]')).find((item) => item.dataset['userId'] === userId);
        (row?.querySelector<HTMLElement>('button[aria-haspopup="menu"]') ?? row)?.focus();
      },
      { injector: this.injector },
    );
  }
}
