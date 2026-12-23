import { Component, computed, inject, linkedSignal, OnInit, signal } from '@angular/core';
import { takeUntilDestroyed, toSignal } from '@angular/core/rxjs-interop';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute, ParamMap, Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { DateRangePicker } from '@masmarino/gabarit/date-picker';
import { formatDateTime } from '@masmarino/gabarit/format';
import { Icon } from '@masmarino/gabarit/icon';
import { GbtInput } from '@masmarino/gabarit/input';
import { ListCard, ListCardState } from '@masmarino/gabarit/list-card';
import { ListRow } from '@masmarino/gabarit/list-row';
import { PageHeader } from '@masmarino/gabarit/page-header';
import { PageLayout } from '@masmarino/gabarit/page-layout';
import { Pagination } from '@masmarino/gabarit/pagination';
import { Panel } from '@masmarino/gabarit/panel';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { BehaviorSubject, catchError, combineLatest, debounceTime, distinctUntilChanged, map, of, Subject, switchMap, tap } from 'rxjs';
import { activeLocale, t, tn } from '../../shared/i18n/translator';
import { PageTitleService } from '../../shell/page-title.service';
import { AdminAuditService, AUDIT_MAX_QUERY_LENGTH, AUDIT_PAGE_SIZE, AuditEvent, AuditFilter, AuditLogPage, AuditUser } from '../admin-audit.service';
import { ABSOLUTE_OPTIONS } from '../row-date';
import { AUDIT_EVENT_TYPES, auditEventPresentation, AuditEventPresentation, isAuditEventType } from './audit-events';

export const SEARCH_DEBOUNCE_MS = 300;

interface AuditQuery extends AuditFilter {
  /** 1-based. */
  page: number;
}

interface DateRange {
  start: Date;
  end: Date | null;
}

interface Person {
  name: string;
  /** Null once the account is gone. */
  link: string[] | null;
}

interface AuditRow {
  id: number;
  event: AuditEventPresentation;
  user: Person | null;
  /** Said once: not after an event or a name that already does. */
  userDeleted: boolean;
  /** Only when it is someone else than the user. */
  actor: string | null;
  /** Only when it says more than the user's name. */
  typedName: string | null;
  repositories: string | null;
  iso: string;
  date: string;
}

const twoDigits = (value: number) => String(value).padStart(2, '0');
/** A day in the address, in the reader's time zone: `toISOString` could give the day before. */
const dayParam = (date: Date) => `${date.getFullYear()}-${twoDigits(date.getMonth() + 1)}-${twoDigits(date.getDate())}`;

function parseDay(value: string | null): Date | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value ?? '');
  if (!match) {
    return null;
  }
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  // The 31st of February would become a day of March.
  return dayParam(date) === value ? date : null;
}

export function parseAuditQuery(params: ParamMap): AuditQuery {
  const page = Number(params.get('page'));
  return {
    q: (params.get('q') ?? '').trim().slice(0, AUDIT_MAX_QUERY_LENGTH),
    types: (params.get('type') ?? '').split(',').filter(isAuditEventType),
    from: parseDay(params.get('from')),
    to: parseDay(params.get('to')),
    page: Number.isInteger(page) && page >= 1 ? page : 1,
  };
}

const sameQuery = (a: AuditQuery, b: AuditQuery) => JSON.stringify(a) === JSON.stringify(b);

function person(user: AuditUser): Person {
  return {
    name: user.username ?? (user.deleted ? t('common.deletedUser') : t('admin.audit.invitee')),
    link: user.deleted ? null : ['/admin/users', user.id],
  };
}

function toRow(event: AuditEvent): AuditRow {
  const { user, actor, typedUsername, repositories } = event;
  const names = repositories.join(', ');
  return {
    id: event.id,
    event: auditEventPresentation(event.type),
    user: user && person(user),
    userDeleted: user !== null && user.deleted && user.username !== null && event.type !== 'UserDeletedByAdmin',
    actor: actor && actor.id !== user?.id ? person(actor).name : null,
    typedName: typedUsername !== null && typedUsername !== user?.username ? typedUsername : null,
    repositories: names === '' ? null : event.type === 'UserDeletedByAdmin' ? t('admin.audit.deletedRepositories', { names }) : t('admin.audit.repository', { name: names }),
    iso: event.occurredAt,
    date: formatDateTime(event.occurredAt, activeLocale(), { ...ABSOLUTE_OPTIONS, second: '2-digit' }),
  };
}

/**
 * The security events of the instance. The address holds the filters and the page, so that a search can be shared and
 * survives a visit to one of the accounts it lists.
 */
@Component({
  selector: 'fg-admin-audit-log',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, RouterLink, Button, DateRangePicker, GbtInput, Icon, ListCard, ListRow, PageHeader, PageLayout, Pagination, Panel, Select],
  templateUrl: './admin-audit-log.html',
  styleUrl: './admin-audit-log.scss',
})
export class AdminAuditLog implements OnInit {
  private audit = inject(AdminAuditService);
  private route = inject(ActivatedRoute);
  private router = inject(Router);
  private pageTitle = inject(PageTitleService);
  private toast = inject(GbtToastService);

  protected readonly pageSize = AUDIT_PAGE_SIZE;
  protected readonly maxQueryLength = AUDIT_MAX_QUERY_LENGTH;
  protected readonly locale = activeLocale;
  protected readonly typeOptions: SelectOption<string>[] = AUDIT_EVENT_TYPES.map((type) => ({ value: type, label: auditEventPresentation(type).label }));

  private query$ = this.route.queryParamMap.pipe(map(parseAuditQuery), distinctUntilChanged(sameQuery));
  protected query = toSignal(this.query$, { requireSync: true });
  /** Follows the address, and what's typed in between. */
  protected text = linkedSignal(() => this.query().q);
  protected range = computed<DateRange | null>(() => {
    const { from, to } = this.query();
    const start = from ?? to;
    return start && { start, end: to ?? start };
  });

  private typed$ = new Subject<string>();
  private reload$ = new BehaviorSubject<void>(undefined);

  /** Kept while the next page loads. */
  private log = signal<AuditLogPage | null>(null);
  protected busy = signal(true);
  private failed = signal(false);
  protected exporting = signal(false);

  protected hasFilters = computed(() => {
    const { q, types, from, to } = this.query();
    return q !== '' || types.length > 0 || from !== null || to !== null;
  });
  protected rows = computed(() => (this.log()?.items ?? []).map(toRow));
  protected total = computed(() => this.log()?.total ?? 0);
  protected summary = computed(() => (this.log() ? tn('admin.audit.count', this.total()) : null));
  protected cardState = computed<ListCardState>(() => {
    if (this.failed()) {
      return 'failed';
    }
    if (!this.log()) {
      return 'loading';
    }
    return this.total() === 0 && !this.hasFilters() ? 'empty' : 'ready';
  });

  protected readonly pageLabel = (page: number) => t('common.pageNumber', { page });
  protected readonly rangeStatus = (start: string | null, end: string | null) =>
    start === null ? '' : end === null ? t('admin.audit.rangeStart', { start }) : t('admin.audit.range', { start, end });

  constructor() {
    this.typed$.pipe(debounceTime(SEARCH_DEBOUNCE_MS), takeUntilDestroyed()).subscribe((text) => this.applySearch(text));
    combineLatest([this.query$, this.reload$])
      .pipe(
        tap(() => this.busy.set(true)),
        switchMap(([query]) =>
          this.audit.list(query, query.page).pipe(
            map((log) => ({ query, log })),
            catchError(() => of({ query, log: null })),
          ),
        ),
        takeUntilDestroyed(),
      )
      .subscribe(({ query, log }) => this.show(query, log));
  }

  ngOnInit(): void {
    this.pageTitle.set(t('nav.auditLog'));
  }

  private show(query: AuditQuery, log: AuditLogPage | null): void {
    const lastPage = log ? Math.max(1, Math.ceil(log.total / (log.perPage || AUDIT_PAGE_SIZE))) : 1;
    if (log && query.page > lastPage) {
      // An old address, or a filter that leaves fewer pages.
      this.navigate({ page: lastPage === 1 ? null : lastPage }, true);
      return;
    }
    this.busy.set(false);
    this.failed.set(log === null);
    this.log.set(log);
  }

  protected reload(): void {
    this.reload$.next();
  }

  protected onTextChange(value: string): void {
    this.text.set(value);
    this.typed$.next(value);
  }

  private applySearch(value: string): void {
    const q = value.trim().slice(0, AUDIT_MAX_QUERY_LENGTH);
    if (q !== this.query().q) {
      this.navigate({ q: q || null, page: null }, true);
    }
  }

  protected selectTypes(types: string[] | null): void {
    this.navigate({ type: types?.join(',') || null, page: null });
  }

  protected selectRange(range: DateRange | null): void {
    this.navigate({ from: range && dayParam(range.start), to: range && dayParam(range.end ?? range.start), page: null });
  }

  protected goTo(page: number): void {
    this.navigate({ page: page === 1 ? null : page });
  }

  protected resetFilters(): void {
    this.text.set('');
    // A search still waiting for its pause would bring the old text back.
    this.typed$.next('');
    this.navigate({ q: null, type: null, from: null, to: null, page: null });
  }

  /** Saves the events of the current filters through a synthetic `<a download>`. */
  protected exportCsv(): void {
    if (this.exporting()) {
      return;
    }
    this.exporting.set(true);
    this.audit.export(this.query()).subscribe({
      next: (blob) => {
        this.exporting.set(false);
        const objectUrl = URL.createObjectURL(blob);
        const link = document.createElement('a');
        link.href = objectUrl;
        link.download = `audit-log-${dayParam(new Date())}.csv`;
        link.click();
        URL.revokeObjectURL(objectUrl);
      },
      error: () => {
        this.exporting.set(false);
        this.toast.show(t('admin.audit.exportFailed'), 'error');
      },
    });
  }

  private navigate(queryParams: Record<string, string | number | null>, replaceUrl = false): void {
    void this.router.navigate([], { relativeTo: this.route, queryParams, queryParamsHandling: 'merge', replaceUrl });
  }
}
