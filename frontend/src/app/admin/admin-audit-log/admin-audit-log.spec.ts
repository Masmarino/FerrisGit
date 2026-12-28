import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { convertToParamMap, provideRouter, Router } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { DateRangePicker } from '@masmarino/gabarit/date-picker';
import { Pagination } from '@masmarino/gabarit/pagination';
import { Select } from '@masmarino/gabarit/select';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { By } from '@angular/platform-browser';
import { PageTitleService } from '../../shell/page-title.service';
import { AuditEvent, AuditLogPage } from '../admin-audit.service';
import { AdminAuditLog, parseAuditQuery, SEARCH_DEBOUNCE_MS } from './admin-audit-log';

const LOG = '/api/admin/audit-log';
const text = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim();

const ADMIN = { id: 'u1', username: 'admin', deleted: false };
const ALICE = { id: 'u2', username: 'alice', deleted: false };

let nextId = 1;
const event = (overrides: Partial<AuditEvent> = {}): AuditEvent => ({
  id: nextId++,
  occurredAt: '2026-12-01T10:20:30Z',
  type: 'LoginSucceeded',
  actor: ALICE,
  user: ALICE,
  typedUsername: null,
  repositories: [],
  tokenId: null,
  ...overrides,
});
const page = (items: AuditEvent[], total = items.length, number = 1): AuditLogPage => ({ items, total, page: number, perPage: 50 });

async function setup(url = '/admin/audit-log') {
  const pageTitle = { set: vi.fn() };
  const toast = { show: vi.fn() };
  TestBed.configureTestingModule({
    providers: [
      provideHttpClient(),
      provideHttpClientTesting(),
      provideRouter([{ path: 'admin/audit-log', component: AdminAuditLog }]),
      { provide: PageTitleService, useValue: pageTitle },
      { provide: GbtToastService, useValue: toast },
    ],
  });
  const harness = await RouterTestingHarness.create(url);
  const http = TestBed.inject(HttpTestingController);
  const refresh = async () => {
    harness.fixture.detectChanges();
    await harness.fixture.whenStable();
    harness.fixture.detectChanges();
  };
  return {
    http,
    pageTitle,
    toast,
    refresh,
    router: TestBed.inject(Router),
    el: () => harness.routeNativeElement as HTMLElement,
    child: <T>(type: new (...args: never[]) => T) => harness.fixture.debugElement.query(By.directive(type)),
    answer: async (body: AuditLogPage) => {
      const request = http.expectOne((r) => r.url === LOG);
      request.flush(body);
      await refresh();
      return request.request;
    },
  };
}

const rowTexts = (el: HTMLElement) => Array.from(el.querySelectorAll('.admin-audit-log__rows > li')).map(text);

describe('parseAuditQuery', () => {
  it('ignores a date that does not exist', () => {
    const query = parseAuditQuery(convertToParamMap({ from: '2026-02-31', to: 'demain', page: '-1' }));

    expect([query.from, query.to, query.page]).toEqual([null, null, 1]);
  });
});

describe('AdminAuditLog', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    TestBed.inject(HttpTestingController).verify();
  });

  it('lists the events with who they are about, who acted and what was typed', async () => {
    const { el, answer, pageTitle } = await setup();
    await answer(
      page([
        event({ type: 'UserDeletedByAdmin', actor: ADMIN, user: { id: 'u3', username: 'bob', deleted: true }, repositories: ['notes', 'site'] }),
        event({ type: 'LoginFailed', actor: null, user: null, typedUsername: 'mallory' }),
        event({ type: 'LoginFailed', actor: null, typedUsername: 'alice' }),
        event({ type: 'GitAccessDenied', actor: null, user: null, typedUsername: 'x', repositories: ['hello'] }),
      ]),
    );

    expect(pageTitle.set).toHaveBeenCalledWith("Journal d'audit");
    expect(text(el().querySelector('.admin-audit-log__summary'))).toBe('4 événements');
    const [deletion, unknown, known, git] = rowTexts(el());
    expect(deletion).toMatch(/^Compte supprimé bob .* par admin dépôts supprimés : notes, site$/);
    expect(unknown).toMatch(/^Échec de connexion .* nom saisi : mallory$/);
    expect(known).toMatch(/^Échec de connexion alice /);
    expect(known).not.toContain('nom saisi');
    expect(git).toMatch(/^Accès Git refusé .* nom saisi : x dépôt : hello$/);
  });

  it('links an account that still exists, and only that one', async () => {
    const { el, answer } = await setup();
    await answer(page([event(), event({ user: { id: 'u3', username: null, deleted: true }, actor: null }), event({ user: { id: 'u4', username: null, deleted: false }, actor: ADMIN })]));

    const users = Array.from(el().querySelectorAll('.admin-audit-log__user'));
    expect(users.map((user) => [text(user), user.getAttribute('href')])).toEqual([
      ['alice', '/admin/users/u2'],
      ['Compte supprimé', null],
      ["Personne invitée, sans nom d'utilisateur·rice", '/admin/users/u4'],
    ]);
    // Someone who acts on their own account is not named twice.
    expect(rowTexts(el())[0]).not.toContain('par ');
  });

  it('says that an account is gone since the event', async () => {
    const { el, answer } = await setup();
    const bob = { id: 'u3', username: 'bob', deleted: true };
    await answer(page([event({ user: bob, actor: bob })]));

    expect(rowTexts(el())[0]).toMatch(/^Connexion réussie bob .* compte supprimé$/);
  });

  it('shows an event it does not know under its own name', async () => {
    const { el, answer } = await setup();
    await answer(page([event({ type: 'SomethingNew' })]));

    expect(rowTexts(el())[0]).toContain('SomethingNew');
  });

  it('takes the filters and the page from the address', async () => {
    const { answer } = await setup('/admin/audit-log?q=alice&type=LoginFailed,Nope&from=2026-12-01&to=2026-12-02&page=2');

    const { params } = await answer(page([event()], 51, 2));
    expect(params.get('q')).toBe('alice');
    expect(params.get('type')).toBe('LoginFailed');
    expect(params.get('from')).toBe(new Date(2026, 11, 1).toISOString());
    expect(params.get('to')).toBe(new Date(2026, 11, 3).toISOString());
    expect(params.get('page')).toBe('2');
  });

  it('searches once the typing pauses, from the first page', async () => {
    const { el, answer, router, refresh } = await setup('/admin/audit-log?page=2');
    await answer(page([event()], 51, 2));
    vi.useFakeTimers();
    const input = el().querySelector<HTMLInputElement>('input[type="search"]')!;
    for (const value of ['al', ' alice ']) {
      input.value = value;
      input.dispatchEvent(new Event('input'));
    }
    await vi.advanceTimersByTimeAsync(SEARCH_DEBOUNCE_MS);
    vi.useRealTimers();
    await refresh();

    expect(router.url).toBe('/admin/audit-log?q=alice');
    await answer(page([event()]));
  });

  it('puts the chosen events and period in the address, and resets them', async () => {
    const { el, answer, router, child, refresh } = await setup();
    await answer(page([event()]));
    expect(el().querySelector('.admin-audit-log__reset')).toBeNull();

    expect(text(el().querySelector('gbt-select'))).toContain('Tous les événements');
    child(Select).triggerEventHandler('ngModelChange', ['LoginFailed', 'MfaDisabled']);
    await refresh();
    await answer(page([event()]));
    expect(text(el().querySelector('gbt-select'))).not.toContain('Tous les événements');
    // A range still being picked has no end: it is that one day.
    child(DateRangePicker).triggerEventHandler('ngModelChange', { start: new Date(2026, 0, 5), end: null });
    await refresh();
    await answer(page([]));

    expect(router.parseUrl(router.url).queryParams).toEqual({ type: 'LoginFailed,MfaDisabled', from: '2026-01-05', to: '2026-01-05' });
    expect(text(el().querySelector('gbt-list-card'))).toContain('Aucun événement ne correspond à ces filtres');

    el().querySelector<HTMLButtonElement>('.admin-audit-log__reset button')!.click();
    await refresh();
    expect(router.url).toBe('/admin/audit-log');
    await answer(page([event()]));
  });

  it('turns the pages, and goes back to the last one from an address beyond it', async () => {
    const { answer, router, child, refresh } = await setup('/admin/audit-log?page=9');
    await answer(page([], 120, 9));
    expect(router.url).toBe('/admin/audit-log?page=3');
    await answer(page([event()], 120, 3));

    child(Pagination).triggerEventHandler('pageChange', 1);
    await refresh();
    expect(router.url).toBe('/admin/audit-log');
    await answer(page([event()], 120));
  });

  it('says when nothing was recorded yet, without filters or export', async () => {
    const { el, answer } = await setup();
    await answer(page([]));

    expect(text(el())).toContain('Aucun événement');
    expect(el().querySelector('gbt-panel')).toBeNull();
    expect(el().querySelector<HTMLButtonElement>('.admin-audit-log__export button')!.disabled).toBe(true);
  });

  it('offers to try again after a failure', async () => {
    const { el, http, answer, refresh } = await setup();
    http.expectOne((r) => r.url === LOG).flush(null, { status: 500, statusText: 'KO' });
    await refresh();
    expect(text(el())).toContain("Impossible de charger le journal d'audit.");

    Array.from(el().querySelectorAll('button')).find((button) => text(button) === 'Réessayer')!.click();
    await answer(page([event()]));
    expect(rowTexts(el()).length).toBe(1);
  });

  it('exports what the filters keep', async () => {
    const { el, http, answer, refresh, toast } = await setup('/admin/audit-log?type=LoginFailed');
    await answer(page([event()]));
    const createObjectURL = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    const names: string[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
      names.push(this.download);
    });
    const button = () => el().querySelector<HTMLButtonElement>('.admin-audit-log__export button')!;

    button().click();
    const request = http.expectOne((r) => r.url === `${LOG}/export`);
    expect(request.request.params.get('type')).toBe('LoginFailed');
    request.flush(new Blob(['id']));
    await refresh();
    expect(createObjectURL).toHaveBeenCalledOnce();
    expect(names[0]).toMatch(/^audit-log-\d{4}-\d{2}-\d{2}\.csv$/);

    button().click();
    http.expectOne((r) => r.url === `${LOG}/export`).flush(new Blob(), { status: 500, statusText: 'KO' });
    expect(toast.show).toHaveBeenCalledWith("Impossible d'exporter le journal. Réessayez plus tard.", 'error');
  });
});
