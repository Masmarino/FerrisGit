import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { SettingsService } from '../../settings/settings.service';
import { RunnerScope, ScopedRunners } from '../runners.service';
import { ScopedRunnersSection } from './scoped-runners';

const text = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim();
const REPOSITORY: RunnerScope = { kind: 'repository', id: 'repo-1' };
const LIST = '/api/repositories/repo-1/runners';
const TOKEN = '/api/repositories/repo-1/runner-registration-token';
const RUNNER = { id: 'r1', name: 'mac-mini', tags: ['macos'], lastHeartbeatAt: null, createdAt: '2026-01-01T00:00:00Z' };

describe('ScopedRunnersSection', () => {
  function setup(data: Partial<ScopedRunners> = {}, scope = REPOSITORY, url = LIST, executionEngine = 'docker-runners') {
    const toast = { show: vi.fn() };
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: GbtToastService, useValue: toast },
        { provide: SettingsService, useValue: { publicSettings: signal({ executionEngine, dockerInJobs: false }) } },
      ],
    });
    const fixture = TestBed.createComponent(ScopedRunnersSection);
    fixture.componentRef.setInput('scope', scope);
    const http = TestBed.inject(HttpTestingController);
    fixture.detectChanges();
    const load = (next: Partial<ScopedRunners> = data) => {
      http.expectOne({ url, method: 'GET' }).flush({ registrationTokenConfigured: false, runners: [], ...next });
      fixture.detectChanges();
    };
    load();
    const el = fixture.nativeElement as HTMLElement;
    const button = (label: string) => Array.from(document.querySelectorAll<HTMLButtonElement>('button')).filter((b) => (b.getAttribute('aria-label') ?? text(b)) === label).at(-1)!;
    const click = (label: string) => {
      button(label).click();
      fixture.detectChanges();
    };
    // The form only listens to a field once its control is registered, a microtask after the dialog opens.
    const type = async (selector: string, value: string) => {
      await fixture.whenStable();
      const input = document.querySelector<HTMLInputElement>(selector)!;
      input.value = value;
      input.dispatchEvent(new Event('input'));
      fixture.detectChanges();
    };
    return { fixture, el, http, toast, load, click, type };
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('lists the runners of the scope, and says where the jobs go when there are none', () => {
    const { el } = setup({ runners: [RUNNER] });
    expect(text(el.querySelector('.runner-rows__name'))).toBe('mac-mini');
    expect(el.querySelector('.runner-rows__scope')).toBeNull();
    TestBed.resetTestingModule();
    expect(text(setup().el.querySelector('gbt-empty-state'))).toContain('Aucun runner enregistré');
  });

  it('registers a runner in the scope and shows its token once', async () => {
    const { fixture, el, http, load, click, type } = setup();
    click('Enregistrer un runner');
    await type('.runner-register gbt-input input', 'mac-mini');
    click('Enregistrer');
    const request = http.expectOne({ url: LIST, method: 'POST' });
    expect(request.request.body).toEqual({ name: 'mac-mini', tags: [] });
    request.flush({ id: 'r1', name: 'mac-mini', tags: [], token: 'fgr_secret' });
    fixture.detectChanges();
    load({ runners: [RUNNER] });
    expect(document.querySelector('.runner-register')).toBeNull();
    expect(text(el.querySelector('fg-runner-token .runner-token__secret'))).toContain('fgr_secret');
  });

  it('says when the scope already has all the runners it may', async () => {
    const { fixture, http, click, type } = setup();
    click('Enregistrer un runner');
    await type('.runner-register gbt-input input', 'more');
    click('Enregistrer');
    http.expectOne({ url: LIST, method: 'POST' }).flush({ error: 'full' }, { status: 409, statusText: 'Conflict' });
    fixture.detectChanges();
    expect(text(document.querySelector('.runner-register gbt-alert'))).toContain('50 runners');
  });

  it('changes the name and the tags of a runner', async () => {
    const { fixture, http, load, click, type } = setup({ runners: [RUNNER] });
    click('Modifier le runner mac-mini');
    await type('.runner-rows__edit gbt-input input', ' studio ');
    click('Retirer le tag macos');
    await type('.runner-rows__edit gbt-tag-input input', 'gpu');
    document.querySelector('.runner-rows__edit gbt-tag-input input')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    fixture.detectChanges();
    click('Enregistrer');
    const request = http.expectOne({ url: `${LIST}/r1`, method: 'PATCH' });
    expect(request.request.body).toEqual({ name: 'studio', tags: ['gpu'] });
    request.flush({ ...RUNNER, name: 'studio', tags: ['gpu'] });
    fixture.detectChanges();
    load({ runners: [{ ...RUNNER, name: 'studio' }] });
    expect(document.querySelector('.runner-rows__edit')).toBeNull();
  });

  it('keeps the dialog open, with the changes, when they could not be saved', async () => {
    const { fixture, http, click, type } = setup({ runners: [RUNNER] });
    click('Modifier le runner mac-mini');
    await type('.runner-rows__edit gbt-input input', 'studio');
    click('Enregistrer');
    http.expectOne({ url: `${LIST}/r1`, method: 'PATCH' }).flush(null, { status: 500, statusText: 'Error' });
    fixture.detectChanges();
    expect(text(document.querySelector('.runner-rows__edit gbt-alert'))).toBe('Impossible de modifier le runner. Réessayez.');
    expect(document.querySelector<HTMLInputElement>('.runner-rows__edit gbt-input input')!.value).toBe('studio');
  });

  it('revokes a runner only once confirmed', () => {
    const { fixture, el, http, load, click } = setup({ runners: [RUNNER] });
    click('Révoquer le runner mac-mini');
    http.expectNone({ method: 'DELETE' });
    click('Révoquer');
    http.expectOne({ url: `${LIST}/r1`, method: 'DELETE' }).flush(null);
    fixture.detectChanges();
    load({ runners: [] });
    expect(el.querySelector('fg-runner-rows')).toBeNull();
  });

  it('generates a registration token at once, but asks before replacing one', () => {
    const { fixture, el, http, load, click } = setup();
    click('Générer un jeton');
    http.expectOne({ url: TOKEN, method: 'POST' }).flush({ token: 'fgrt_first' });
    fixture.detectChanges();
    load({ registrationTokenConfigured: true });
    expect(text(el.querySelector('fg-runner-token .runner-token__secret'))).toContain('fgrt_first');

    click('Remplacer le jeton');
    http.expectNone({ url: TOKEN, method: 'POST' });
    click('Remplacer le jeton');
    http.expectOne({ url: TOKEN, method: 'POST' }).flush({ token: 'fgrt_second' });
    fixture.detectChanges();
    load({ registrationTokenConfigured: true });
    expect(text(el.querySelector('fg-runner-token .runner-token__secret'))).toContain('fgrt_second');
  });

  it('puts the switch back when the server refuses to change who serves the repository', () => {
    const { fixture, el, http, toast } = setup({ ownRunnersOnly: false });
    const toggle = el.querySelector<HTMLElement>('gbt-switch [role="switch"], gbt-switch input')!;
    toggle.click();
    fixture.detectChanges();
    const request = http.expectOne({ url: '/api/repositories/repo-1/runner-settings', method: 'PUT' });
    expect(request.request.body).toEqual({ ownRunnersOnly: true });
    expect(fixture.componentInstance['data']()?.ownRunnersOnly).toBe(true);
    request.flush(null, { status: 500, statusText: 'Server Error' });
    fixture.detectChanges();
    expect(fixture.componentInstance['data']()?.ownRunnersOnly).toBe(false);
    expect(toast.show).toHaveBeenCalledWith("Impossible d'enregistrer le réglage.", 'error');
  });

  it('has no such switch outside a repository, and warns when jobs run on Kubernetes', () => {
    const { el } = setup({}, { kind: 'user' }, '/api/me/runners', 'kubernetes');
    expect(el.querySelector('gbt-switch')).toBeNull();
    expect(text(el.querySelector('gbt-alert'))).toContain("n'en recevront aucun");
  });

  it('says that only jobs with tags come here when both engines work', () => {
    const { el } = setup({}, REPOSITORY, LIST, 'kubernetes-and-runners');
    expect(text(el.querySelector('gbt-alert'))).toContain('les jobs sans tag s\'exécutent sur Kubernetes');
  });
});
