import { afterNextRender, Component, computed, DestroyRef, ElementRef, inject, Injector, OnInit, signal, viewChild } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Card } from '@masmarino/gabarit/card';
import { ConfirmDangerModal } from '@masmarino/gabarit/confirm-danger-modal';
import { DescriptionList, DescriptionListEntry } from '@masmarino/gabarit/description-list';
import { EmptyState } from '@masmarino/gabarit/empty-state';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { formatBytes } from '../../../shared/format-bytes';
import { Icon } from '@masmarino/gabarit/icon';
import { ListCard, ListCardState } from '@masmarino/gabarit/list-card';
import { ListRow } from '@masmarino/gabarit/list-row';
import { Menu, MenuItem } from '@masmarino/gabarit/menu';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { Panel } from '@masmarino/gabarit/panel';
import { Skeleton } from '@masmarino/gabarit/skeleton';
import { Spinner } from '@masmarino/gabarit/spinner';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { AdminUser, AdminUserRepository, AdminUsersService } from '../../admin-users.service';
import { MeService } from '../../../shell/me.service';
import { PageTitleService } from '../../../shell/page-title.service';
import { AccountActionDialog } from '../account-action-dialog';
import { AccountActions } from '../account-actions';
import { LinkMailFailed } from '../link-mail-failed/link-mail-failed';
import { rowDate } from '../../row-date';
import { accountGone, accountState, adminAction, apiMessage, LAST_ADMIN_REFUSED, lastMaintainerGroup, mfaPresentation, SUPER_ADMIN } from '../admin-user-presentation';
import { activeLocale, t, tn } from '../../../shared/i18n/translator';
import { TranslocoPipe } from '@jsverse/transloco';

type LoadState = 'loading' | 'loaded' | 'failed';
type View = 'loading' | 'failed' | 'not-found' | 'self' | 'ready';

const USERS_LINK = '/admin/users';
const bytes = (value: number) => formatBytes(value, activeLocale());

/** Sum of the known sizes, so a lower bound when some couldn't be computed. */
export function totalSize(repositories: AdminUserRepository[]): { label: string; complete: boolean } | null {
  if (repositories.length === 0) {
    return null;
  }
  const known = repositories.filter((repository) => repository.sizeBytes !== null && repository.sizeBytes !== undefined);
  const sum = known.reduce((total, repository) => total + (repository.sizeBytes ?? 0), 0);
  if (known.length === 0) {
    return { label: t('admin.users.detail.unknownSize'), complete: false };
  }
  return known.length === repositories.length ? { label: bytes(sum), complete: true } : { label: t('admin.users.detail.atLeast', { size: bytes(sum) }), complete: false };
}

/** Everything the deletion destroys, listed before the administrator types the username. */
export function deletionMessage(username: string, repositories: AdminUserRepository[]): string {
  const size = totalSize(repositories);
  let personal: string;
  if (!size) {
    personal = t('admin.users.detail.noPersonal', { name: username });
  } else if (repositories.length === 1) {
    personal = t('admin.users.detail.onePersonal', { size: size.label });
  } else {
    const weight = size.label === t('admin.users.detail.unknownSize') ? size.label : t('admin.users.detail.inTotal', { size: size.label });
    personal = t('admin.users.detail.manyPersonal', { count: repositories.length, weight });
  }
  return [
    t('admin.users.detail.accountDeleted', { name: username }),
    personal,
    t('admin.users.detail.groupKept'),
    t('admin.users.detail.contributionsKept'),
    t('admin.users.detail.contributionsDeleted'),
    t('admin.users.detail.irreversible'),
  ].join('\n');
}

export function deletionRefusal(username: string, message: unknown): string | null {
  if (message === LAST_ADMIN_REFUSED) {
    return t('admin.users.detail.lastAdmin', { name: username });
  }
  const group = lastMaintainerGroup(message);
  if (group !== null) {
    return t('admin.users.detail.lastMaintainer', { name: username, group });
  }
  return null;
}

/**
 * No single-user endpoint, so the page reads the capped list (`GET /admin/users`) and picks the account from it.
 * Your own account isn't managed here.
 */
@Component({
  selector: 'fg-admin-user-detail',
  standalone: true,
  imports: [
    TranslocoPipe,
    RouterLink,
    GbtDateTimePipe,
    GbtRelativeTimePipe,
    AccountActionDialog,
    Alert,
    Badge,
    Button,
    Card,
    ConfirmDangerModal,
    DescriptionList,
    EmptyState,
    Icon,
    LinkMailFailed,
    ListCard,
    ListRow,
    Menu,
    MenuItem,
    PageHeader,
    PageLayout,
    Panel,
    Skeleton,
    Spinner,
  ],
  templateUrl: './admin-user-detail.html',
  styleUrl: './admin-user-detail.scss',
})
export class AdminUserDetail implements OnInit {
  private users = inject(AdminUsersService);
  private route = inject(ActivatedRoute);
  private router = inject(Router);
  private me = inject(MeService);
  private pageTitle = inject(PageTitleService);
  private toast = inject(GbtToastService);
  private destroyRef = inject(DestroyRef);
  private host = inject<ElementRef<HTMLElement>>(ElementRef);
  private injector = inject(Injector);

  protected userId = signal('');
  protected user = signal<AdminUser | null>(null);
  private mailFailedAlert = viewChild(LinkMailFailed);
  protected readonly accounts = new AccountActions({
    mailAlert: this.mailFailedAlert,
    patch: (id, patch) => this.user.update((user) => (user?.id === id ? { ...user, ...patch } : user)),
    reload: () => this.load(),
    focusActions: () => this.focusActions(),
    gone: () => {
      this.accountGone();
      return true;
    },
  });
  protected loadState = signal<LoadState>('loading');
  protected repositories = signal<AdminUserRepository[]>([]);
  protected repositoriesState = signal<LoadState>('loading');

  private meKnown = computed(() => this.me.id() !== '');
  protected view = computed<View>(() => {
    if (this.loadState() === 'loading') return 'loading';
    if (this.loadState() === 'failed') return 'failed';
    const user = this.user();
    if (!user) return 'not-found';
    return user.id === this.me.id() ? 'self' : 'ready';
  });

  protected readonly superAdmin = SUPER_ADMIN;
  protected header = computed(() => {
    const user = this.user();
    if (!user) return null;
    const now = new Date();
    const { state, expiry } = accountState(user, now);
    return { state, expiry, mfa: mfaPresentation(user), created: rowDate(user.createdAt, now) };
  });
  protected actions = computed(() => {
    const user = this.user();
    if (!user || !this.meKnown()) return null;
    const invited = user.state === 'invited';
    return { canResend: invited, canResetPassword: !invited, canResetMfa: !invited && user.mfaEnabled, admin: adminAction(user.isAdmin) };
  });
  protected busy = computed(() => this.accounts.busy().get(this.userId()) ?? null);

  protected repositoriesCard = computed<ListCardState>(() => {
    const state = this.repositoriesState();
    return state === 'loading' ? 'loading' : state === 'failed' ? 'failed' : this.repositories().length === 0 ? 'empty' : 'ready';
  });
  protected repositoryRows = computed(() =>
    this.repositories().map((repository) => {
      const isPublic = repository.visibility === 'public';
      return {
        repository,
        icon: isPublic ? 'globe' : 'lock',
        kindLabel: isPublic ? t('common.publicRepository') : t('common.privateRepository'),
        visibility: isPublic ? { label: t('common.public'), variant: 'info' as const } : { label: t('common.private'), variant: 'neutral' as const },
        size: repository.sizeBytes === null || repository.sizeBytes === undefined ? null : bytes(repository.sizeBytes),
      };
    }),
  );
  protected repositoriesSummary = computed(() => (this.repositoriesState() === 'loaded' ? tn('admin.users.repositories', this.repositories().length) : null));
  protected repositoryFacts = computed<DescriptionListEntry[]>(() => {
    if (this.repositoriesState() !== 'loaded') return [];
    const size = totalSize(this.repositories());
    return [
      { term: t('common.repositories'), value: String(this.repositories().length) },
      { term: t('common.totalSize'), value: size ? size.label : '—' },
    ];
  });

  protected deletionRefused = signal<string | null>(null);

  protected deleteOpen = signal(false);
  protected deleting = signal(false);

  protected deleteMessage = computed(() => deletionMessage(this.user()?.username ?? '', this.repositories()));
  protected canDelete = computed(() => this.meKnown() && this.repositoriesState() === 'loaded');

  protected readonly usersLink = USERS_LINK;
  protected readonly skeletonLines = ['70%', '55%', '62%'];

  ngOnInit(): void {
    this.pageTitle.set(t('admin.users.detail.title'));
    this.route.paramMap.pipe(takeUntilDestroyed(this.destroyRef)).subscribe((params) => {
      this.userId.set(params.get('id') ?? '');
      this.user.set(null);
      this.loadState.set('loading');
      this.accounts.dismissMailFailure();
      this.deletionRefused.set(null);
      this.load();
      this.loadRepositories();
    });
  }

  private load(): void {
    const id = this.userId();
    this.users.list().subscribe({
      next: (list) => {
        const user = list.find((item) => item.id === id) ?? null;
        this.user.set(user);
        this.loadState.set('loaded');
        this.pageTitle.set(user ? user.username : t('admin.users.detail.notFound'));
      },
      error: () => this.loadState.set('failed'),
    });
  }

  private loadRepositories(): void {
    this.repositoriesState.set('loading');
    this.users.repositories(this.userId()).subscribe({
      next: (repositories) => {
        this.repositories.set(repositories);
        this.repositoriesState.set('loaded');
      },
      error: () => this.repositoriesState.set('failed'),
    });
  }

  protected retryLoad(): void {
    this.loadState.set('loading');
    this.load();
    if (this.repositoriesState() === 'failed') {
      this.loadRepositories();
    }
  }

  protected retryRepositories(): void {
    this.loadRepositories();
  }

  private accountGone(): void {
    this.toast.show(accountGone(), 'error');
    void this.router.navigateByUrl(USERS_LINK);
  }

  private focusActions(): void {
    afterNextRender(() => this.host.nativeElement.querySelector<HTMLElement>('.admin-user-detail__menu button[aria-haspopup="menu"]')?.focus(), { injector: this.injector });
  }

  protected dismissRefusal(): void {
    this.deletionRefused.set(null);
  }

  askDelete(): void {
    if (!this.canDelete()) return;
    this.deletionRefused.set(null);
    this.deleteOpen.set(true);
  }

  protected cancelDelete(): void {
    if (!this.deleting()) {
      this.deleteOpen.set(false);
    }
  }

  protected confirmDelete(): void {
    const user = this.user();
    if (!user || this.deleting()) return;
    this.deleting.set(true);
    this.users.deleteUser(user.id).subscribe({
      next: () => {
        this.deleting.set(false);
        this.deleteOpen.set(false);
        this.toast.show(t('admin.users.detail.deleted', { name: user.username }));
        void this.router.navigateByUrl(USERS_LINK);
      },
      error: (err: { status?: number; error?: unknown }) => {
        this.deleting.set(false);
        this.deleteOpen.set(false);
        if (err.status === 404) {
          this.accountGone();
          return;
        }
        const refusal = err.status === 409 ? deletionRefusal(user.username, apiMessage(err)) : null;
        if (refusal) {
          // An expected refusal the administrator can act on: keep it on the page until dismissed, not in a passing toast.
          this.deletionRefused.set(refusal);
          afterNextRender(() => this.host.nativeElement.querySelector<HTMLElement>('.admin-user-detail__refusal')?.focus(), { injector: this.injector });
        } else if (err.status === 400) {
          this.toast.show(t('admin.users.detail.cannotDeleteSelf'), 'error');
        } else {
          this.toast.show(t('admin.users.detail.deleteFailed'), 'error');
        }
      },
    });
  }
}
