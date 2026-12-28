import { LOCALE_ID } from '@angular/core';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter, Router } from '@angular/router';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { DashboardProject, DashboardResponse } from '../dashboard.service';
import { dashboardIssue, dashboardMergeRequest, EMPTY_DASHBOARD, waitingJob } from '../testing';
import { HomePage } from './home-page';

const text = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
const ready = dashboardMergeRequest({ id: 'mr1', title: 'Afficher le vent', mergeable: true, approvedBy: ['ines'] });
const toReview = dashboardMergeRequest({ id: 'mr2', title: 'Cache sur disque' });

describe('HomePage', () => {
  beforeEach(() => localStorage.removeItem('ferrisgit.postponed'));
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  function setup() {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([]), { provide: LOCALE_ID, useValue: 'fr' }] });
    const fixture = TestBed.createComponent(HomePage);
    const http = TestBed.inject(HttpTestingController);
    const el: HTMLElement = fixture.nativeElement;
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const toast = vi.spyOn(TestBed.inject(GbtToastService), 'show');
    fixture.detectChanges();
    return { fixture, http, el, navigate, toast };
  }

  function loaded(data: Partial<DashboardResponse> = {}, projects: DashboardProject[] = []) {
    const page = setup();
    page.http.expectOne('/api/dashboard').flush({ ...EMPTY_DASHBOARD, ...data });
    page.http.expectOne('/api/dashboard/projects').flush(projects);
    page.fixture.detectChanges();
    const press = (label: string) => {
      const button = Array.from(page.el.querySelectorAll('button')).find((b) => text(b) === label);
      if (!button) throw new Error(`No button "${label}"`);
      button.click();
      page.fixture.detectChanges();
    };
    return { ...page, press };
  }

  const titles = (el: HTMLElement) => [text(el.querySelector('.home-page__first-title')), ...Array.from(el.querySelectorAll('.home-page__next .home-page__title')).map(text)];

  it('counts what awaits the reader and says how much there is to read', () => {
    const { el } = loaded({ mergeRequestsToReview: [toReview, ready], assignedIssues: [dashboardIssue({ number: 5, title: 'Lieu favori' })] });

    expect(text(el.querySelector('h1'))).toBe('3 choses vous attendent');
    expect(text(el.querySelector('.home-page__hint'))).toBe("13 lignes à relire. Le plus rapide d'abord.");
    expect(titles(el)).toEqual(['Afficher le vent', 'Cache sur disque', 'Lieu favori']);
  });

  it('says so when nothing awaits the reader', () => {
    const { el } = loaded();

    expect(text(el.querySelector('h1'))).toBe('Rien ne vous attend');
    expect(el.querySelector('.home-page__first')).toBeNull();
  });

  it('merges in place, then asks again what is left', () => {
    const { el, fixture, http, press, toast } = loaded({ mergeRequestsToReview: [ready, toReview] });

    press('Fusionner');
    http.expectOne({ method: 'POST', url: '/api/merge-requests/mr1/merge' }).flush({ outcome: 'merged' });
    http.expectOne('/api/dashboard').flush({ ...EMPTY_DASHBOARD, mergeRequestsToReview: [toReview] });
    fixture.detectChanges();

    expect(toast).toHaveBeenCalledOnce();
    expect(titles(el)).toEqual(['Cache sur disque']);
  });

  it('opens the merge request when it conflicts', () => {
    const { http, press, navigate } = loaded({ mergeRequestsToReview: [ready] });

    press('Fusionner');
    http.expectOne('/api/merge-requests/mr1/merge').flush({ outcome: 'conflicting' });

    expect(navigate).toHaveBeenCalledWith(['/repositories', 'atelier', 'meteo', '-', 'merge-requests', 'mr1']);
  });

  it('starts a manual job, and keeps it there when it could not', () => {
    const { el, fixture, http, press } = loaded({ waitingJobs: [waitingJob()] });

    press('Lancer deploy');
    http.expectOne({ method: 'POST', url: '/api/pipelines/p9/jobs/j1/play' }).flush(null, { status: 500, statusText: 'error' });
    fixture.detectChanges();

    expect(titles(el)).toEqual(['Lancer deploy dans meteo']);
    press('Lancer deploy');
    http.expectOne('/api/pipelines/p9/jobs/j1/play').flush({});
    http.expectOne('/api/dashboard').flush(EMPTY_DASHBOARD);
  });

  it('puts an issue in progress before opening it, and opens it even when refused', () => {
    const { http, press, navigate } = loaded({ assignedIssues: [dashboardIssue({ number: 5 })] });

    press('Commencer');
    const request = http.expectOne({ method: 'PATCH', url: '/api/repositories/r1/issues/5/status' });
    expect(request.request.body).toEqual({ status: 'in_progress' });
    request.flush(null, { status: 403, statusText: 'Forbidden' });

    expect(navigate).toHaveBeenCalledWith(['/repositories', 'atelier', 'meteo', '-', 'issues', '5']);
  });

  it('puts off the first one behind the others, for the day', () => {
    const { el, press } = loaded({ mergeRequestsToReview: [ready, toReview] });

    press('Plus tard');

    expect(titles(el)).toEqual(['Cache sur disque', 'Afficher le vent']);
    expect(JSON.parse(localStorage.getItem('ferrisgit.postponed')!).keys).toEqual(['mr-mr1']);
  });

  it('shows eight at first and the others on demand', () => {
    const { el, press } = loaded({ assignedIssues: Array.from({ length: 12 }, (_, i) => dashboardIssue({ number: i })) });

    expect(titles(el)).toHaveLength(8);
    press('Afficher 4 de plus');
    expect(titles(el)).toHaveLength(12);
  });

  it('shows two weeks of each project and how it stands', () => {
    const days = Array.from({ length: 14 }, (_, i) => i % 7 === 0);
    const project = (name: string, fields: Partial<DashboardProject>): DashboardProject => ({
      repository: { id: name, name, path: ['atelier', name] },
      starred: false,
      days,
      lastCommitAt: new Date().toISOString(),
      openMergeRequests: 0,
      ...fields,
    });
    const quiet = new Date(Date.now() - 12.5 * 24 * 60 * 60 * 1000).toISOString();
    const { el } = loaded({}, [project('meteo', { openMergeRequests: 3 }), project('site', {}), project('notes', { lastCommitAt: quiet }), project('neuf', { lastCommitAt: null })]);

    expect(Array.from(el.querySelectorAll('.home-page__project-status')).map(text)).toEqual(['3 demandes en cours', 'À jour', 'Calme depuis 12 jours', 'Vide']);
    expect(el.querySelectorAll('.home-page__project')[0].querySelectorAll('.home-page__day')).toHaveLength(2);
    expect(text(el.querySelector('.home-page__project .sr-only'))).toBe('2 jours de travail en deux semaines');
  });

  it('offers to try again when it could not load', () => {
    const { el, fixture, http } = setup();
    http.expectOne('/api/dashboard').flush(null, { status: 500, statusText: 'error' });
    http.expectOne('/api/dashboard/projects').flush(null, { status: 500, statusText: 'error' });
    fixture.detectChanges();

    expect(text(el.querySelector('gbt-alert'))).toContain("Le tableau de bord n'a pas pu être chargé");
    el.querySelector<HTMLButtonElement>('gbt-alert button')!.click();
    http.expectOne('/api/dashboard').flush(EMPTY_DASHBOARD);
    http.expectOne('/api/dashboard/projects').flush([]);
    fixture.detectChanges();

    expect(text(el.querySelector('h1'))).toBe('Rien ne vous attend');
  });
});
