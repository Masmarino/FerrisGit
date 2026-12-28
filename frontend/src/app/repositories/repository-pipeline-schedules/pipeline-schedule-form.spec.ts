import { LOCALE_ID } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { PipelineScheduleForm } from './pipeline-schedule-form';
import { PipelineSchedule } from '../repository-settings.service';

const NIGHTLY: PipelineSchedule = {
  id: 's1',
  description: 'Tests de la nuit',
  cron: '30 2 * * *',
  timezone: 'Europe/Paris',
  branch: 'release',
  variables: { SUITE: 'full' },
  active: true,
  owner: { id: 'u1', username: 'carol' },
  nextRunAt: '2026-12-23T01:30:00Z',
  lastRunAt: null,
  lastError: null,
  lastPipeline: null,
  createdAt: '2026-12-01T00:00:00Z',
  updatedAt: '2026-12-01T00:00:00Z',
};

describe('PipelineScheduleForm', () => {
  const WORKFLOWS = [
    { key: null, path: '.ferrisgit-ci.yml', name: null, on: ['push', 'schedule'], inputs: {}, error: null },
    { key: 'nightly', path: '.ferrisgit/workflows/nightly.yml', name: 'Nightly', on: ['schedule'], inputs: {}, error: null },
    { key: 'release', path: '.ferrisgit/workflows/release.yml', name: 'Release', on: ['manual'], inputs: {}, error: null },
  ];

  function setup(schedule: PipelineSchedule | null = null, me = 'carol') {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), { provide: LOCALE_ID, useValue: 'fr' }] });
    const fixture = TestBed.createComponent(PipelineScheduleForm);
    fixture.componentRef.setInput('repositoryId', 'repo-1');
    fixture.componentRef.setInput('schedule', schedule);
    fixture.componentRef.setInput('currentUsername', me);
    const saved: PipelineSchedule[] = [];
    fixture.componentInstance.saved.subscribe((s) => saved.push(s));
    fixture.detectChanges();
    const http = TestBed.inject(HttpTestingController);
    http.expectOne('/api/repositories/repo-1/branches').flush([
      { name: 'feature', isDefault: false, tipSha: 'abc' },
      { name: 'main', isDefault: true, tipSha: 'abc' },
    ]);
    http.expectOne((request) => request.url === '/api/repositories/repo-1/workflows').flush({ ref: 'main', workflows: WORKFLOWS });
    fixture.detectChanges();
    return { fixture, component: fixture.componentInstance, http, saved, el: fixture.nativeElement as HTMLElement };
  }

  it('starts a new schedule on the default branch, active, every night at 2', () => {
    const { component } = setup();

    expect(component.branch()).toBe('main');
    expect(component.cron()).toBe('0 2 * * *');
    expect(component.active()).toBe(true);
    expect(component.timezone()).not.toBe('');
  });

  it('creates a schedule with the variables that have a name', () => {
    const { component, http, saved } = setup();
    component.description.set(' Nuit ');
    component.timezone.set('Europe/Paris');
    component.addVariable();
    component.setVariable(0, { key: 'SUITE', value: 'full' });
    component.addVariable();

    component.submit();
    const request = http.expectOne('/api/repositories/repo-1/pipeline-schedules');
    expect(request.request.method).toBe('POST');
    expect(request.request.body).toEqual({ description: 'Nuit', cron: '0 2 * * *', timezone: 'Europe/Paris', branch: 'main', workflow: null, variables: { SUITE: 'full' }, active: true });
    request.flush({ ...NIGHTLY, id: 's2' });

    expect(saved.map((s) => s.id)).toEqual(['s2']);
  });

  it('fills in a schedule being edited and replaces it whole', () => {
    const { component, http } = setup(NIGHTLY);
    expect(component.branch()).toBe('release');
    expect(component.variables()).toEqual([{ key: 'SUITE', value: 'full' }]);

    component.active.set(false);
    component.submit();
    const request = http.expectOne('/api/repositories/repo-1/pipeline-schedules/s1');
    expect(request.request.method).toBe('PUT');
    expect(request.request.body.active).toBe(false);
    expect(request.request.body.branch).toBe('release');
  });

  it('offers the workflows a schedule can start, and sends the chosen one', () => {
    const { component, http } = setup();
    component.description.set('Nuit');

    expect(component['workflowOptions']().map((option) => option.value)).toEqual(['', 'nightly']);
    component.workflow.set('nightly');
    component.submit();

    expect(http.expectOne('/api/repositories/repo-1/pipeline-schedules').request.body.workflow).toBe('nightly');
  });

  it('keeps showing the workflow of a schedule that its branch no longer has', () => {
    const { component } = setup({ ...NIGHTLY, workflow: 'gone' });

    expect(component.workflow()).toBe('gone');
    expect(component['workflowOptions']().map((option) => option.value)).toEqual(['', 'gone', 'nightly']);
  });

  it('warns that saving a schedule someone else owns makes it yours', () => {
    const { el } = setup(NIGHTLY, 'dave');

    expect(el.textContent).toContain("Cette planification utilise les droits de carol. En l'enregistrant, vous en devenez propriétaire");
  });

  it("keeps the dialog open with the server's reason on a refusal", () => {
    const { component, http, saved, fixture, el } = setup();
    component.description.set('Nuit');
    component.cron.set('* * * * *');

    component.submit();
    http.expectOne('/api/repositories/repo-1/pipeline-schedules').flush({ error: 'a schedule runs at most once every 5 minutes' }, { status: 400, statusText: 'Bad Request' });
    fixture.detectChanges();

    expect(saved).toEqual([]);
    expect(el.textContent).toContain('a schedule runs at most once every 5 minutes');
  });

  it('refuses a variable name a job could not see', () => {
    const { component, http } = setup();
    component.description.set('Nuit');
    component.addVariable();
    component.setVariable(0, { key: '1-BAD', value: 'x' });

    component.submit();
    http.expectNone('/api/repositories/repo-1/pipeline-schedules');
  });
});
