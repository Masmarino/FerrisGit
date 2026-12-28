import { LOCALE_ID } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController } from '@angular/common/http/testing';
import { provideHttpClientTesting } from '@angular/common/http/testing';
import { Router, provideRouter } from '@angular/router';
import { formatDateTime, formatRelativeTime } from '@masmarino/gabarit/format';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { PipelineDetail } from './pipeline-detail';
import { JobSummary, PipelineDetail as PipelineDetailModel, PipelineReport } from '../pipelines.service';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { PageTitleService } from '../../shell/page-title.service';

const RELATIVE_OPTIONS = { style: 'short', maxUnit: 'day', absoluteAfterDays: 30 } as const;
const ABSOLUTE_OPTIONS = { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' } as const;
const relativeTime = (iso: string) => formatRelativeTime(iso, 'fr', undefined, RELATIVE_OPTIONS);
const absoluteDateTime = (iso: string) => formatDateTime(iso, 'fr', ABSOLUTE_OPTIONS);

const DETAIL_URL = '/api/pipelines/pipeline-1';
const REPORTS_URL = '/api/pipelines/pipeline-1/reports';

function makeJob(overrides: Partial<JobSummary> = {}): JobSummary {
  return {
    id: 'job-1',
    stage: 'build',
    name: 'compile',
    status: 'pending',
    needs: [],
    tags: [],
    logs: '',
    createdAt: '2026-01-01T00:00:00Z',
    startedAt: null,
    finishedAt: null,
    ...overrides,
  };
}

function makePipeline(overrides: Partial<PipelineDetailModel> = {}): PipelineDetailModel {
  return {
    id: 'pipeline-1',
    commitSha: 'abcdef1234567890',
    status: 'running',
    createdAt: '2026-01-01T00:00:00Z',
    finishedAt: null,
    triggeredBy: null,
    commitMessage: null,
    error: null,
    jobs: [],
    ...overrides,
  };
}

describe('PipelineDetail', () => {
  function setup(jobId: string | null = null) {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([]), { provide: LOCALE_ID, useValue: 'fr' }],
    });
    const fixture = TestBed.createComponent(PipelineDetail);
    fixture.componentRef.setInput('repositoryId', 'repo-1');
    fixture.componentRef.setInput('pipelineId', 'pipeline-1');
    fixture.componentRef.setInput('path', ['admin', 'my-repo']);
    fixture.componentRef.setInput('jobId', jobId);
    fixture.detectChanges();
    return { fixture };
  }

  describe('page header', () => {
    const text = (el: Element | null | undefined) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

    function load(overrides: Partial<PipelineDetailModel>, role: 'owner' | 'contributor' | 'maintainer' | 'reader' | null = null) {
      TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([]), { provide: LOCALE_ID, useValue: 'fr' }] });
      if (role) {
        TestBed.inject(RepositoryContextService).current.set({ repositoryId: 'repo-1', path: ['admin', 'my-repo'], role, ancestors: [], groupId: null });
      }
      const fixture = TestBed.createComponent(PipelineDetail);
      fixture.componentRef.setInput('repositoryId', 'repo-1');
      fixture.componentRef.setInput('pipelineId', 'pipeline-1');
      fixture.componentRef.setInput('path', ['admin', 'my-repo']);
      fixture.detectChanges();
      TestBed.inject(HttpTestingController).expectOne(DETAIL_URL).flush(makePipeline(overrides));
      fixture.detectChanges();
      return fixture.nativeElement as HTMLElement;
    }

    it('says in its title what became of the pipeline, and gives its number under it', () => {
      const el = load({ id: '3f2a9c1e-7b4d-4e21-9a0b-5c6d7e8f9a0b', status: 'failed', finishedAt: '2026-01-01T00:00:10Z', jobs: [makeJob({ name: 'unit', status: 'failed' })] });

      expect(text(el.querySelector('gbt-page-header h1'))).toBe('unit a échoué');
      expect(text(el.querySelector('.pipeline-detail__number'))).toBe('Pipeline #3f2a9c1e');
    });

    it('shows the same title in the shell header once the pipeline is loaded', () => {
      load({ id: '3f2a9c1e-7b4d-4e21-9a0b-5c6d7e8f9a0b' });

      expect(TestBed.inject(PageTitleService).title()).toBe('Pipeline #3f2a9c1e');
    });

    it('names the branch or the tag the pipeline runs for, and neither when it has none', () => {
      const ref = (overrides: Partial<PipelineDetailModel>) => {
        const found = text(load(overrides).querySelector('.pipeline-detail__meta .pipeline-detail__ref'));
        TestBed.resetTestingModule();
        return found;
      };

      expect(ref({ branch: 'feature/x', tag: null })).toBe('Branche feature/x');
      expect(ref({ branch: null, tag: 'v1.0' })).toBe('Tag v1.0');
      expect(ref({ branch: null, tag: null })).toBe('');
    });

    it('writes the short SHA, the commit message, and when and by whom the pipeline was triggered under the title', () => {
      const createdAt = '2026-01-01T00:00:00Z';
      const el = load({ createdAt, status: 'success', finishedAt: '2026-01-01T00:00:10Z', commitMessage: 'Paginer la liste des tickets', triggeredBy: { id: 'u1', username: 'alice' } });

      const meta = el.querySelector('gbt-page-header .pipeline-detail__meta')!;
      const chip = meta.querySelector('gbt-badge.pipeline-detail__sha')!;
      const sha = chip.querySelector('.gbt-badge__label')!;
      expect(text(sha)).toBe('abcdef12');
      expect(sha.getAttribute('title')).toBe('abcdef1234567890');
      expect(text(meta.querySelector('.pipeline-detail__message'))).toBe('Paginer la liste des tickets');
      const time = meta.querySelector('time')!;
      expect(time.getAttribute('datetime')).toBe(createdAt);
      expect(time.getAttribute('title')).toBe(absoluteDateTime(createdAt));
      expect(text(meta)).toContain('alice');
      expect(text(time)).toBe(relativeTime(createdAt));
      expect(text(meta.querySelector('.pipeline-detail__timing'))).toBe('durée 10 s');
    });

    it('leaves out the commit message and the author when they are unknown', () => {
      const el = load({ status: 'success', finishedAt: '2026-01-01T00:00:10Z', commitMessage: null, triggeredBy: null });

      const meta = el.querySelector('gbt-page-header .pipeline-detail__meta')!;
      expect(meta.querySelector('.pipeline-detail__message')).toBeNull();
      expect(meta.querySelector('.pipeline-detail__author')).toBeNull();
    });

    it('offers "Annuler la pipeline" in the header actions to a writer while the pipeline runs, not to a reader', () => {
      const writer = load({ status: 'running' }, 'contributor');
      const cancel = Array.from(writer.querySelectorAll('.gbt-page-header__actions button')).find((button) => text(button) === 'Annuler la pipeline');
      expect(cancel).toBeTruthy();

      TestBed.resetTestingModule();
      const reader = load({ status: 'running' }, 'reader');
      expect(reader.querySelector('.gbt-page-header__actions button')).toBeNull();
    });
  });

  describe('running it again', () => {
    const finished = { status: 'failed', finishedAt: '2026-01-01T00:00:10Z', jobs: [makeJob({ id: 'j1', status: 'success' }), makeJob({ id: 'j2', name: 'unit', status: 'failed' })] } as const;

    function load(options: { role?: 'contributor' | 'reader'; jobId?: string; pipeline?: Partial<PipelineDetailModel> } = {}) {
      TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([]), { provide: LOCALE_ID, useValue: 'fr' }] });
      TestBed.inject(RepositoryContextService).current.set({ repositoryId: 'repo-1', path: ['admin', 'my-repo'], role: options.role ?? 'contributor', ancestors: [], groupId: null });
      const fixture = TestBed.createComponent(PipelineDetail);
      fixture.componentRef.setInput('repositoryId', 'repo-1');
      fixture.componentRef.setInput('pipelineId', 'pipeline-1');
      fixture.componentRef.setInput('path', ['admin', 'my-repo']);
      fixture.componentRef.setInput('jobId', options.jobId ?? null);
      fixture.detectChanges();
      const http = TestBed.inject(HttpTestingController);
      http.expectOne(DETAIL_URL).flush(makePipeline({ ...finished, jobs: [...finished.jobs], ...options.pipeline }));
      fixture.detectChanges();
      const el = fixture.nativeElement as HTMLElement;
      const button = (label: string) => Array.from(el.querySelectorAll('button')).find((b) => b.textContent?.trim() === label);
      const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
      const toasts = () => TestBed.inject(GbtToastService).toasts().map((toast) => toast.message);
      return { fixture, http, el, button, navigate, toasts };
    }

    it('is offered on a finished pipeline with jobs, to who can write', () => {
      const offered = (options: Parameters<typeof load>[0]) => {
        const found = load(options).button('Tout relancer') !== undefined;
        TestBed.resetTestingModule();
        return found;
      };

      expect(offered({})).toBe(true);
      expect(offered({ role: 'reader' })).toBe(false);
      expect(offered({ pipeline: { status: 'running', finishedAt: null } })).toBe(false);
      expect(offered({ pipeline: { jobs: [], error: 'invalid' } })).toBe(false);
    });

    it('starts a new pipeline, once, and opens it', () => {
      const { http, button, navigate, fixture } = load();

      button('Tout relancer')!.click();
      button('Tout relancer')!.click();
      const request = http.expectOne('/api/pipelines/pipeline-1/rerun');
      expect(request.request.method).toBe('POST');
      request.flush(makePipeline({ id: 'pipeline-2' }));

      expect(navigate).toHaveBeenCalledWith(['/repositories', 'admin', 'my-repo', '-', 'pipelines', 'pipeline-2']);
      fixture.componentRef.setInput('pipelineId', 'pipeline-2');
      fixture.detectChanges();
      http.expectOne('/api/pipelines/pipeline-2').flush(makePipeline({ id: 'pipeline-2', status: 'success', finishedAt: '2026-01-01T00:00:10Z', rerunOf: '3f2a9c1e-7b4d' }));
      fixture.detectChanges();
      const original = (fixture.nativeElement as HTMLElement).querySelector('.pipeline-detail__original')!;
      expect(original.textContent).toBe('#3f2a9c1e');
      expect(original.getAttribute('href')).toBe('/repositories/admin/my-repo/-/pipelines/3f2a9c1e-7b4d');
    });

    it('is offered for the one job that failed, from any page of the pipeline', () => {
      const { button, http, navigate } = load();
      button('Relancer unit')!.click();
      http.expectOne('/api/pipelines/pipeline-1/jobs/j2/rerun').flush(makePipeline({ id: 'pipeline-2' }));
      expect(navigate).toHaveBeenCalledOnce();
    });

    it('is offered on the page of each job when several failed', () => {
      const jobs = [makeJob({ id: 'j1', status: 'success' }), makeJob({ id: 'j2', name: 'unit', status: 'failed' }), makeJob({ id: 'j3', name: 'lint', status: 'failed' })];
      const succeeded = load({ jobId: 'j1', pipeline: { jobs } });
      expect(succeeded.button('Relancer unit')).toBeUndefined();
      expect(succeeded.button('Relancer ce job')).toBeUndefined();
      TestBed.resetTestingModule();

      const failed = load({ jobId: 'j3', pipeline: { jobs } });
      failed.button('Relancer ce job')!.click();
      failed.http.expectOne('/api/pipelines/pipeline-1/jobs/j3/rerun').flush(makePipeline({ id: 'pipeline-2' }));
      expect(failed.navigate).toHaveBeenCalledOnce();
    });

    it.each([
      [403, null, 'Sur une branche protégée, seul·e un·e mainteneur·euse peut relancer une pipeline.'],
      [409, 'mr-1', 'Une pipeline de cette demande de fusion est déjà en cours.'],
      [400, 'mr-1', 'Relance impossible : la demande de fusion est fermée ou sa branche a changé.'],
      [400, null, 'Impossible de relancer la pipeline.'],
    ])('says why it was refused (%s, merge request %s)', (status, mergeRequestId, message) => {
      const { http, button, toasts, navigate, fixture } = load({ pipeline: { mergeRequestId } });

      button('Tout relancer')!.click();
      http.expectOne('/api/pipelines/pipeline-1/rerun').flush({ error: 'no' }, { status, statusText: 'Refused' });
      fixture.detectChanges();

      expect(toasts()).toContain(message);
      expect(navigate).not.toHaveBeenCalled();
      expect(button('Tout relancer')!.disabled).toBe(false);
    });
  });

  describe('artifacts', () => {
    const built = makePipeline({
      status: 'success',
      finishedAt: '2026-01-01T00:00:10Z',
      jobs: [
        makeJob({
          id: 'j1',
          status: 'success',
          finishedAt: '2026-01-01T00:00:10Z',
          artifactPaths: ['dist/'],
          artifacts: { sizeBytes: 2048, createdAt: '2026-01-01T00:00:10Z', expiresAt: '2026-01-31T00:00:10Z' },
        }),
      ],
    });

    function load() {
      TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([]), { provide: LOCALE_ID, useValue: 'fr' }] });
      TestBed.inject(RepositoryContextService).current.set({ repositoryId: 'repo-1', path: ['admin', 'my-repo'], role: 'reader', ancestors: [], groupId: null });
      const fixture = TestBed.createComponent(PipelineDetail);
      fixture.componentRef.setInput('repositoryId', 'repo-1');
      fixture.componentRef.setInput('pipelineId', 'pipeline-1');
      fixture.componentRef.setInput('path', ['admin', 'my-repo']);
      fixture.componentRef.setInput('jobId', 'j1');
      fixture.detectChanges();
      const http = TestBed.inject(HttpTestingController);
      http.expectOne(DETAIL_URL).flush(built);
      fixture.detectChanges();
      const el = fixture.nativeElement as HTMLElement;
      const button = () => el.querySelector('.pipeline-job__artifacts button') as HTMLButtonElement;
      const toasts = () => TestBed.inject(GbtToastService).toasts().map((toast) => toast.message);
      return { http, button, toasts };
    }

    it('lets a Reader save the archive under the job name', () => {
      const { http, button } = load();
      const objectUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:artifacts');
      const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
      const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
        expect(this.download).toBe('compile-artifacts.tar.gz');
        expect(this.href).toBe('blob:artifacts');
      });

      button().click();
      const request = http.expectOne('/api/pipelines/pipeline-1/jobs/j1/artifacts');
      expect(request.request.responseType).toBe('blob');
      request.flush(new Blob(['archive']));

      expect(click).toHaveBeenCalledTimes(1);
      expect(revoke).toHaveBeenCalledWith('blob:artifacts');
      objectUrl.mockRestore();
      revoke.mockRestore();
      click.mockRestore();
    });

    it.each([
      [404, 'Ces artefacts ont expiré.'],
      [500, 'Impossible de télécharger les artefacts.'],
    ])('says why it could not (%s) and reloads the pipeline', (status, message) => {
      const { http, button, toasts } = load();

      button().click();
      http.expectOne('/api/pipelines/pipeline-1/jobs/j1/artifacts').flush(new Blob(['no']), { status, statusText: 'Refused' });

      expect(toasts()).toContain(message);
      http.expectOne(DETAIL_URL);
    });
  });

  describe('reports', () => {
    const report = (overrides: Partial<PipelineReport> = {}): PipelineReport => ({
      id: 'r1',
      jobId: 'j1',
      jobName: 'unit',
      format: 'junit',
      name: 'unit',
      sizeBytes: 2048,
      createdAt: '2026-01-01T00:00:10Z',
      fileName: 'unit-unit.junit.xml',
      ...overrides,
    });

    function load(reports: PipelineReport[]) {
      const { fixture } = setup();
      const http = TestBed.inject(HttpTestingController);
      http.expectOne(DETAIL_URL).flush(makePipeline({ status: 'success', finishedAt: '2026-01-01T00:00:10Z' }));
      http.expectOne(REPORTS_URL).flush(reports);
      fixture.detectChanges();
      const el = fixture.nativeElement as HTMLElement;
      const toasts = () => TestBed.inject(GbtToastService).toasts().map((toast) => toast.message);
      return { http, el, toasts };
    }

    it('lists what the jobs attached on the summary, and nothing when there is none', () => {
      const { el } = load([report(), report({ id: 'r2', format: 'sarif', name: 'sarif', jobName: 'scan' })]);
      const items = Array.from(el.querySelectorAll('[data-report]'));
      expect(el.querySelector('.pipeline-reports__title')?.textContent).toContain('Rapports (2)');
      expect(items.map((item) => item.querySelector('.pipeline-reports__format')?.textContent?.trim())).toEqual(['JUnit', 'SARIF']);
      expect(items[1].textContent).toContain('du job scan');

      TestBed.resetTestingModule();
      expect(load([]).el.querySelector('.pipeline-reports')).toBeNull();
    });

    it('keeps the page when the list fails to load', () => {
      const { fixture } = setup();
      const http = TestBed.inject(HttpTestingController);
      http.expectOne(DETAIL_URL).flush(makePipeline({ status: 'success', finishedAt: '2026-01-01T00:00:10Z' }));
      http.expectOne(REPORTS_URL).flush('no', { status: 500, statusText: 'Error' });
      fixture.detectChanges();
      const el = fixture.nativeElement as HTMLElement;
      expect(el.querySelector('gbt-page-header')).not.toBeNull();
      expect(el.querySelector('.pipeline-reports')).toBeNull();
      expect(TestBed.inject(GbtToastService).toasts()).toHaveLength(0);
    });

    it('saves a report under the name the server gives it', () => {
      const { http, el } = load([report()]);
      const objectUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:report');
      const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
      const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
        expect(this.download).toBe('unit-unit.junit.xml');
      });

      (el.querySelector('.pipeline-reports__download button') as HTMLButtonElement).click();
      const request = http.expectOne('/api/pipelines/pipeline-1/reports/r1');
      expect(request.request.responseType).toBe('blob');
      request.flush(new Blob(['<testsuites/>'], { type: 'application/xml' }));

      expect(click).toHaveBeenCalledTimes(1);
      expect(revoke).toHaveBeenCalledWith('blob:report');
      objectUrl.mockRestore();
      revoke.mockRestore();
      click.mockRestore();
    });

    it('says when a report could not be downloaded', () => {
      const { http, el, toasts } = load([report()]);
      (el.querySelector('.pipeline-reports__download button') as HTMLButtonElement).click();
      http.expectOne('/api/pipelines/pipeline-1/reports/r1').flush(new Blob(['no']), { status: 500, statusText: 'Error' });
      expect(toasts()).toContain('Impossible de télécharger le rapport.');
    });
  });

  describe('manual jobs', () => {
    const waiting = {
      status: 'success',
      finishedAt: '2026-01-01T00:00:10Z',
      jobs: [makeJob({ id: 'j1', status: 'success' }), makeJob({ id: 'j2', stage: 'deploy', name: 'release', status: 'manual', manual: true })],
    } as const;

    function load(options: { role?: 'contributor' | 'reader'; jobId?: string; pipeline?: Partial<PipelineDetailModel> } = {}) {
      TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([]), { provide: LOCALE_ID, useValue: 'fr' }] });
      TestBed.inject(RepositoryContextService).current.set({ repositoryId: 'repo-1', path: ['admin', 'my-repo'], role: options.role ?? 'contributor', ancestors: [], groupId: null });
      const fixture = TestBed.createComponent(PipelineDetail);
      fixture.componentRef.setInput('repositoryId', 'repo-1');
      fixture.componentRef.setInput('pipelineId', 'pipeline-1');
      fixture.componentRef.setInput('path', ['admin', 'my-repo']);
      fixture.componentRef.setInput('jobId', options.jobId ?? null);
      fixture.detectChanges();
      const http = TestBed.inject(HttpTestingController);
      http.expectOne(DETAIL_URL).flush(makePipeline({ ...waiting, jobs: [...waiting.jobs], ...options.pipeline }));
      fixture.detectChanges();
      const el = fixture.nativeElement as HTMLElement;
      const buttons = (label: string) => Array.from(el.querySelectorAll('button')).filter((b) => b.textContent?.trim() === label);
      const toasts = () => TestBed.inject(GbtToastService).toasts().map((toast) => toast.message);
      return { fixture, http, el, buttons, toasts };
    }

    it('lists the jobs no runner can take, to everyone who reads the pipeline', () => {
      const jobs = [makeJob({ id: 'j1', status: 'success' }), makeJob({ id: 'j2', name: 'mac', status: 'pending', tags: ['macos'], noMatchingRunner: true })];
      const banner = load({ role: 'reader', pipeline: { status: 'running', finishedAt: null, jobs } }).el.querySelector('.pipeline-detail__no-runner')!;
      expect(banner.textContent).toContain('Aucun runner disponible pour ces jobs');
      expect(banner.querySelectorAll('li').length).toBe(1);
      expect(banner.querySelector('li')!.textContent).toMatch(/mac\s*macos/);
      expect(banner.textContent).not.toContain('Un job sans image');
      TestBed.resetTestingModule();

      const onMachine = [makeJob({ id: 'j1', name: 'sign', status: 'pending', tags: ['macos'], image: null, noMatchingRunner: true })];
      expect(load({ pipeline: { status: 'running', finishedAt: null, jobs: onMachine } }).el.querySelector('.pipeline-detail__no-runner')!.textContent).toContain('Un job sans image demande un runner');
      TestBed.resetTestingModule();

      expect(load().el.querySelector('.pipeline-detail__no-runner')).toBeNull();
    });

    it('offers to start a job that waits for it, to who can write', () => {
      expect(load().buttons('Lancer')).toHaveLength(1);
      TestBed.resetTestingModule();

      const reader = load({ role: 'reader' });
      expect(reader.buttons('Lancer')).toHaveLength(0);
      expect(reader.el.querySelector('fg-pipeline-timeline')!.textContent).toContain('À lancer');
    });

    it('starts one, then follows the pipeline it reopens', () => {
      const { http, buttons, fixture, el, toasts } = load();

      buttons('Lancer')[0].click();
      const request = http.expectOne('/api/pipelines/pipeline-1/jobs/j2/play');
      expect(request.request.method).toBe('POST');
      request.flush(makeJob({ id: 'j2', name: 'release', status: 'pending', manual: true, startedBy: { id: 'u1', username: 'alice' } }));
      expect(toasts()).toContain('Job lancé.');
      http.expectOne(DETAIL_URL).flush(
        makePipeline({ status: 'running', jobs: [makeJob({ id: 'j1', status: 'success' }), makeJob({ id: 'j2', stage: 'deploy', name: 'release', status: 'pending', manual: true, startedBy: { id: 'u1', username: 'alice' } })] }),
      );
      fixture.detectChanges();

      expect(buttons('Lancer')).toHaveLength(0);
    });

    it('offers it on the page of the job, which says who started it once started', () => {
      const manual = load({ jobId: 'j2' });
      expect(manual.buttons('Lancer ce job').length).toBe(1);
      expect(manual.el.querySelector('.pipeline-job__logs')!.textContent).toContain('Ce job se lance manuellement.');
      TestBed.resetTestingModule();

      const started = load({
        jobId: 'j2',
        pipeline: { jobs: [makeJob({ id: 'j2', name: 'release', status: 'success', manual: true, startedBy: { id: 'u1', username: 'alice' } })] },
      });
      expect(started.buttons('Lancer ce job').length).toBe(0);
      expect(started.el.querySelector('.pipeline-job__started-by')!.textContent).toBe('Lancé par alice');
    });

    it.each([
      [403, 'Cette branche est protégée : seul·e un·e mainteneur·euse peut lancer ses jobs.'],
      [409, 'Ce job a déjà été lancé.'],
      [500, 'Impossible de lancer ce job.'],
    ])('says why it was refused (%s)', (status, message) => {
      const { http, buttons, toasts } = load();

      buttons('Lancer')[0].click();
      http.expectOne('/api/pipelines/pipeline-1/jobs/j2/play').flush({ error: 'no' }, { status, statusText: 'Refused' });

      expect(toasts()).toContain(message);
      http.expectOne(DETAIL_URL);
    });

    it('shows the variables a pipeline was started with, and that it was started by hand', () => {
      const { el } = load({ pipeline: { source: 'web', variables: { DEPLOY_ENV: 'staging' } } });

      expect(el.querySelector('.pipeline-detail__by-hand')!.textContent).toContain('lancée à la main');
      const variables = el.querySelector('.pipeline-detail__variables')!;
      expect(variables.querySelector('dt')!.textContent).toBe('DEPLOY_ENV');
      expect(variables.querySelector('dd')!.textContent).toBe('staging');
    });

    it('says which schedule started a scheduled pipeline, or that it was deleted since', () => {
      const named = load({ pipeline: { source: 'schedule', schedule: { id: 's1', description: 'Tests de la nuit' } } });
      expect(named.el.querySelector('.pipeline-detail__scheduled')!.textContent).toContain('lancée par la planification « Tests de la nuit »');
    });

    it('says a scheduled pipeline comes from a deleted schedule once it is gone', () => {
      const gone = load({ pipeline: { source: 'schedule', schedule: null } });
      expect(gone.el.querySelector('.pipeline-detail__scheduled')!.textContent).toContain('lancée par une planification supprimée');
    });
  });

  describe('views', () => {
    const jobs = [
      makeJob({ id: 'j1', stage: 'prepare', name: 'hello', status: 'success', startedAt: '2026-01-01T00:00:00Z', finishedAt: '2026-01-01T00:00:03Z' }),
      makeJob({ id: 'j2', stage: 'check', name: 'app-health', status: 'failed', logs: 'boom' }),
    ];

    function load(jobId: string | null) {
      const { fixture } = setup(jobId);
      TestBed.inject(HttpTestingController).expectOne(DETAIL_URL).flush(makePipeline({ status: 'failed', finishedAt: '2026-01-01T00:00:10Z', jobs }));
      fixture.detectChanges();
      return fixture.nativeElement as HTMLElement;
    }

    it('shows the jobs over time and the log of the one that failed', () => {
      const el = load(null);
      expect(el.querySelector('fg-pipeline-overview')).not.toBeNull();
      expect(el.querySelector('fg-pipeline-failure h2')?.textContent).toBe('app-health');
      expect(el.querySelector('fg-pipeline-failure a')?.getAttribute('href')).toBe('/repositories/admin/my-repo/-/pipelines/pipeline-1/jobs/j2');
      expect(el.querySelector('fg-pipeline-job')).toBeNull();
    });

    it('renders the job view for the selected job', () => {
      const el = load('j2');
      expect(el.querySelector('fg-pipeline-job')).not.toBeNull();
      expect(el.querySelector('fg-pipeline-failure')).toBeNull();
      expect(el.querySelector('fg-pipeline-timeline a[aria-current]')?.textContent).toContain('app-health');
      expect(el.querySelector('.pipeline-job__logs')?.textContent).toContain('boom');
    });

    it('shows a not-found message with a link back to the summary for an unknown job', () => {
      const el = load('missing');
      expect(el.querySelector('fg-pipeline-job')).toBeNull();
      expect(el.querySelector('.pipeline-detail__not-found')?.textContent).toContain('introuvable');
      expect(el.querySelector('.pipeline-detail__not-found a')?.getAttribute('href')).toBe('/repositories/admin/my-repo/-/pipelines/pipeline-1');
    });

    it('shows the pipeline duration in the header', () => {
      const el = load(null);
      expect(el.querySelector('.pipeline-detail__duration')?.textContent).toContain('10\u00a0s');
    });
  });

  describe('invalid pipeline file', () => {
    function loadFailed(overrides: Partial<PipelineDetailModel> = {}) {
      const { fixture } = setup();
      TestBed.inject(HttpTestingController).expectOne(DETAIL_URL).flush(
        makePipeline({ status: 'failed', finishedAt: '2026-01-01T00:00:00Z', error: 'job \'a\' needs \'ghost\', which is not a declared job', ...overrides }),
      );
      fixture.detectChanges();
      return fixture.nativeElement as HTMLElement;
    }

    it('explains the failure in an error alert with the parser message in a fixed-width block', () => {
      const el = loadFailed();

      const alert = el.querySelector('gbt-alert.pipeline-detail__error')!;
      const message = alert.querySelector('pre.pipeline-detail__error-message')!;
      expect(message.textContent).toBe("job 'a' needs 'ghost', which is not a declared job");
    });

    it('says so in the title and shows no job, since the pipeline has none', () => {
      const el = loadFailed();

      expect(el.querySelector('gbt-page-header h1')?.textContent).toBe('Fichier de pipeline invalide');
      expect(el.querySelector('fg-pipeline-overview')).toBeNull();
    });

    it('does not show the alert for a pipeline whose file was fine', () => {
      const { fixture } = setup();
      TestBed.inject(HttpTestingController).expectOne(DETAIL_URL).flush(makePipeline({ status: 'failed', finishedAt: '2026-01-01T00:00:10Z', jobs: [makeJob({ status: 'failed' })] }));
      fixture.detectChanges();

      const el = fixture.nativeElement as HTMLElement;
      expect(el.querySelector('gbt-alert')).toBeNull();
      expect(el.querySelector('fg-pipeline-overview')).not.toBeNull();
    });

    it('stops polling: an invalid pipeline is final from the start', () => {
      vi.useFakeTimers();
      try {
        const { fixture } = setup();
        const httpMock = TestBed.inject(HttpTestingController);
        httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'failed', error: 'invalid YAML: boom' }));
        fixture.detectChanges();

        vi.advanceTimersByTime(15000);
        httpMock.expectNone(DETAIL_URL);
      } finally {
        vi.useRealTimers();
      }
    });
  });

  describe('skipped jobs', () => {
    it('says which job kept them from running', () => {
      const { fixture } = setup();
      TestBed.inject(HttpTestingController).expectOne(DETAIL_URL).flush(
        makePipeline({
          status: 'failed',
          finishedAt: '2026-01-01T00:00:10Z',
          jobs: [
            makeJob({ id: 'j1', stage: 'build', name: 'compile', status: 'failed', startedAt: '2026-01-01T00:00:00Z', finishedAt: '2026-01-01T00:00:05Z' }),
            makeJob({ id: 'j2', stage: 'test', name: 'unit', status: 'skipped' }),
          ],
        }),
      );
      fixture.detectChanges();

      const el = fixture.nativeElement as HTMLElement;
      const row = [...el.querySelectorAll('fg-pipeline-timeline li')].find((item) => item.textContent?.includes('unit'))!;
      expect(row.querySelector('.sr-only')?.textContent?.trim()).toBe('Ignoré');
      expect(row.textContent).toContain('Bloqué par compile');
      expect(el.querySelector('gbt-page-header h1')?.textContent).toBe('compile a échoué');
    });
  });

  describe('running pipeline', () => {
    it('names the job that runs', () => {
      const { fixture } = setup();
      TestBed.inject(HttpTestingController).expectOne(DETAIL_URL).flush(makePipeline({ status: 'running', jobs: [makeJob({ status: 'running', startedAt: '2026-01-01T00:00:00Z' })] }));
      fixture.detectChanges();

      expect(fixture.nativeElement.querySelector('h1').textContent).toBe('compile est en cours');
    });
  });

  describe('header', () => {
    function header(overrides: Partial<PipelineDetailModel>) {
      const { fixture } = setup();
      TestBed.inject(HttpTestingController).expectOne(DETAIL_URL).flush(makePipeline(overrides));
      fixture.detectChanges();
      return fixture.nativeElement as HTMLElement;
    }

    it.each(['success', 'failed', 'canceled'] as const)('shows a dash as the duration of a %s pipeline without a finish time', (status) => {
      const el = header({ status, finishedAt: null });
      expect(el.querySelector('.pipeline-detail__duration')?.textContent?.trim()).toBe('—');
    });

    it('shows the real duration of a finished pipeline', () => {
      const el = header({ status: 'success', finishedAt: '2026-01-01T00:00:10Z' });
      expect(el.querySelector('.pipeline-detail__duration')?.textContent?.trim()).toBe('10\u00a0s');
    });

    it('shows a live duration for a running pipeline', () => {
      const el = header({ status: 'running', createdAt: new Date(Date.now() - 65_000).toISOString() });
      expect(el.querySelector('.pipeline-detail__duration')?.textContent?.trim()).toMatch(/^1\s+min\s+\d+$/);
    });
  });

  describe('why it failed', () => {
    const PIPELINES_URL = '/api/repositories/repo-1/pipelines';
    const failed = makePipeline({ status: 'failed', branch: 'theme', createdAt: '2026-01-02T00:00:00Z', finishedAt: '2026-01-02T00:00:10Z', jobs: [makeJob({ name: 'unit', status: 'failed' })] });

    function load() {
      const { fixture } = setup();
      const http = TestBed.inject(HttpTestingController);
      http.expectOne(DETAIL_URL).flush(failed);
      return { fixture, http, el: fixture.nativeElement as HTMLElement };
    }

    it('names the tests that failed, from the JUnit report', () => {
      const { fixture, http, el } = load();
      http.expectOne(REPORTS_URL).flush([{ id: 'r1', jobId: 'job-1', jobName: 'unit', format: 'junit', name: 'junit', sizeBytes: 10, createdAt: '2026-01-02T00:00:10Z', fileName: 'a.xml' }]);
      http.expectOne('/api/pipelines/pipeline-1/reports/r1').flush('<testsuite><testcase name="vent"><failure message="vent inconnu"/></testcase><testcase name="pluie"/></testsuite>');
      fixture.detectChanges();

      expect(el.querySelector('h1')?.textContent).toBe('1 test en échec sur 2');
      expect(el.querySelector('fg-pipeline-cause')?.textContent).toContain('ventvent inconnu');
    });

    it('says since which commit the branch fails', () => {
      const { fixture, http, el } = load();
      const { jobs, ...summary } = failed;
      http.expectOne(PIPELINES_URL).flush([
        summary,
        { ...summary, id: 'pipeline-0', commitSha: '2222222222', commitMessage: 'Casse le vent', createdAt: '2026-01-01T12:00:00Z' },
        { ...summary, id: 'pipeline-00', commitSha: '1111111111', status: 'success', createdAt: '2026-01-01T00:00:00Z' },
      ]);
      http.expectOne('/api/repositories/repo-1/branches').flush([{ name: 'main', tipSha: '1', isDefault: true }]);
      fixture.detectChanges();

      expect(jobs).toHaveLength(1);
      const cause = el.querySelector('fg-pipeline-cause')!;
      expect(cause.textContent).toContain('La branche réussissait avant ce commit.');
      expect(cause.textContent).toContain('Casse le vent');
      expect(cause.querySelector('a')?.getAttribute('href')).toBe('/repositories/admin/my-repo/-/pipelines/pipeline-0');
    });

    it('does without either when they fail to load', () => {
      const { fixture, http, el } = load();
      http.expectOne(PIPELINES_URL).flush('no', { status: 500, statusText: 'Error' });
      fixture.detectChanges();

      expect(el.querySelector('h1')?.textContent).toBe('unit a échoué');
      expect(el.querySelector('fg-pipeline-cause')).toBeNull();
      expect(TestBed.inject(GbtToastService).toasts()).toHaveLength(0);
    });
  });

  describe('polling', () => {
    beforeEach(() => {
      vi.useFakeTimers();
    });

    afterEach(() => {
      vi.useRealTimers();
    });

    it('keeps polling with new HTTP requests while the pipeline is non-terminal', () => {
      const { fixture } = setup();
      const httpMock = TestBed.inject(HttpTestingController);

      httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'running' }));
      fixture.detectChanges();

      vi.advanceTimersByTime(3000);
      httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'running' }));
      fixture.detectChanges();

      vi.advanceTimersByTime(3000);
      httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'pending' }));
      fixture.detectChanges();

      // The reports are read again with each poll: a running job attaches them as it goes.
      expect(httpMock.match(REPORTS_URL)).toHaveLength(3);
      // The past is read once.
      expect(httpMock.match('/api/repositories/repo-1/pipelines')).toHaveLength(1);
      httpMock.verify();
    });

    it('stops polling once a poll response reports a terminal status', () => {
      const { fixture } = setup();
      const httpMock = TestBed.inject(HttpTestingController);

      httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'running' }));
      fixture.detectChanges();

      vi.advanceTimersByTime(3000);
      httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'success' }));
      fixture.detectChanges();

      vi.advanceTimersByTime(15000);
      httpMock.expectNone(DETAIL_URL);
    });

    it('does not restart polling when the initial response is already terminal', () => {
      const { fixture } = setup();
      const httpMock = TestBed.inject(HttpTestingController);

      httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'failed' }));
      fixture.detectChanges();

      vi.advanceTimersByTime(15000);
      httpMock.expectNone(DETAIL_URL);
    });

    it('ngOnDestroy clears the poll interval so no further HTTP request fires after teardown', () => {
      const { fixture } = setup();
      const httpMock = TestBed.inject(HttpTestingController);

      httpMock.expectOne(DETAIL_URL).flush(makePipeline({ status: 'running' }));
      fixture.detectChanges();

      fixture.destroy();

      vi.advanceTimersByTime(15000);
      httpMock.expectNone(DETAIL_URL);
    });

    it('drops a stale response that resolves after a newer request has already been issued', () => {
      const { fixture } = setup();
      const httpMock = TestBed.inject(HttpTestingController);

      // Request A (from ngOnInit) is still in flight when B starts. Calling the private refresh() directly makes the overlap deterministic.
      const [requestA] = httpMock.match(DETAIL_URL);
      expect(requestA).toBeTruthy();
      (fixture.componentInstance as unknown as { refresh(): void })['refresh']();
      const [requestB] = httpMock.match(DETAIL_URL);
      expect(requestB).toBeTruthy();

      requestB.flush(makePipeline({ status: 'running', commitSha: 'from-b' }));
      fixture.detectChanges();

      // A, the older request, resolves after B: its response has to be dropped.
      requestA.flush(makePipeline({ status: 'running', commitSha: 'from-a' }));
      fixture.detectChanges();

      expect(fixture.nativeElement.textContent).toContain('from-b');
      expect(fixture.nativeElement.textContent).not.toContain('from-a');
    });
  });
});
