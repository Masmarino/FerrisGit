import { LOCALE_ID } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { RunPipelineModal } from './run-pipeline-modal';
import { PipelineSummary, WorkflowFile } from '../pipelines.service';

describe('RunPipelineModal', () => {
  const MAIN: WorkflowFile = { key: null, path: '.ferrisgit-ci.yml', name: null, on: ['push', 'tag', 'merge_request', 'schedule', 'manual'], inputs: {}, error: null };
  const RELEASE: WorkflowFile = {
    key: 'release',
    path: '.ferrisgit/workflows/release.yml',
    name: 'Release',
    on: ['manual'],
    inputs: {
      version: { type: 'string', description: 'The version', required: true, default: null, options: [] },
      dry_run: { type: 'boolean', description: null, required: false, default: 'true', options: [] },
      channel: { type: 'choice', description: null, required: false, default: 'stable', options: ['stable', 'beta'] },
    },
    error: null,
  };
  const TESTS: WorkflowFile = { key: 'tests', path: '.ferrisgit/workflows/tests.yml', name: 'Tests', on: ['push'], inputs: {}, error: null };

  function setup(refs: { branches?: { name: string; isDefault: boolean }[]; tags?: string[]; workflows?: WorkflowFile[] | 'unavailable' } = {}) {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), { provide: LOCALE_ID, useValue: 'fr' }] });
    const fixture = TestBed.createComponent(RunPipelineModal);
    fixture.componentRef.setInput('repositoryId', 'repo-1');
    const started: PipelineSummary[] = [];
    fixture.componentInstance.started.subscribe((pipeline) => started.push(pipeline));
    fixture.detectChanges();
    const http = TestBed.inject(HttpTestingController);
    const branches = refs.branches ?? [
      { name: 'feature', isDefault: false },
      { name: 'main', isDefault: true },
    ];
    http.expectOne('/api/repositories/repo-1/branches').flush(branches.map((branch) => ({ ...branch, tipSha: 'abc' })));
    http.expectOne('/api/repositories/repo-1/tags').flush((refs.tags ?? ['v1.0']).map((name) => ({ name, targetSha: 'abc' })));
    const listed = http.expectOne((request) => request.url === '/api/repositories/repo-1/workflows');
    expect(listed.request.params.get('ref')).toBe(branches.find((branch) => branch.isDefault)?.name ?? branches[0]?.name);
    if (refs.workflows === 'unavailable') {
      listed.flush({ error: 'not found' }, { status: 404, statusText: 'Not Found' });
    } else {
      listed.flush({ ref: 'main', workflows: refs.workflows ?? [MAIN] });
    }
    fixture.detectChanges();
    return { fixture, component: fixture.componentInstance, http, started, el: fixture.nativeElement as HTMLElement };
  }

  it('starts on the default branch with no variable', () => {
    const { component } = setup();

    expect(component.branch()).toBe('main');
    expect(component.tag()).toBe('v1.0');
    expect(component.variables()).toEqual([]);
  });

  it('sends the branch and the variables that have a name, then hands the new pipeline over', () => {
    const { component, http, started } = setup();
    component.addVariable();
    component.setVariable(0, { key: ' DEPLOY_ENV ', value: 'staging' });
    component.addVariable();

    component.submit();
    const request = http.expectOne('/api/repositories/repo-1/pipelines');
    expect(request.request.body).toEqual({ branch: 'main', variables: { DEPLOY_ENV: 'staging' } });
    request.flush({ id: 'pipeline-9' });

    expect(started.map((pipeline) => pipeline.id)).toEqual(['pipeline-9']);
  });

  it('runs on a tag when asked', () => {
    const { component, http } = setup();
    component.kind.set('tag');

    component.submit();

    expect(http.expectOne('/api/repositories/repo-1/pipelines').request.body).toEqual({ tag: 'v1.0', variables: {} });
  });

  it('holds back a variable name the server would refuse', () => {
    const { component, http, fixture, el } = setup();
    component.addVariable();
    component.setVariable(0, { key: '1BAD', value: 'x' });
    fixture.detectChanges();

    component.submit();

    http.expectNone('/api/repositories/repo-1/pipelines');
    expect(el.querySelector('.run-pipeline__invalid')!.textContent).toContain('1BAD');
  });

  it('shows why the server refused, and stays open', () => {
    const { component, http, fixture, el, started } = setup();

    component.submit();
    http.expectOne('/api/repositories/repo-1/pipelines').flush({ error: "'TOKEN' is a protected or masked variable" }, { status: 400, statusText: 'Bad Request' });
    fixture.detectChanges();
    expect(el.querySelector('gbt-alert')!.textContent).toContain("'TOKEN' is a protected or masked variable");

    component.submit();
    http.expectOne('/api/repositories/repo-1/pipelines').flush({ error: 'no' }, { status: 403, statusText: 'Forbidden' });
    fixture.detectChanges();
    expect(el.querySelector('gbt-alert')!.textContent).toContain('seul·e un·e mainteneur·euse peut y lancer une pipeline');
    expect(started).toEqual([]);
  });

  it('lists what starts by hand, the main file first, and fills a workflow\'s inputs with their defaults', () => {
    const { component, fixture, el } = setup({ workflows: [MAIN, RELEASE, TESTS] });

    expect(component.workflowKey()).toBe('');
    component.chooseWorkflow('release');
    fixture.detectChanges();

    expect(component.inputs()).toEqual({ dry_run: 'true', channel: 'stable' });
    expect(el.textContent).toContain('Entrées');
    expect(el.querySelector('.run-pipeline__variables')!.textContent).not.toContain('Variables');
  });

  it('holds a required input back, then sends the inputs with the workflow', () => {
    const { component, http } = setup({ workflows: [MAIN, RELEASE] });
    component.chooseWorkflow('release');

    component.submit();
    http.expectNone('/api/repositories/repo-1/pipelines');

    component.setInput('version', '1.4.0');
    component.setInput('dry_run', 'false');
    component.submit();
    expect(http.expectOne('/api/repositories/repo-1/pipelines').request.body).toEqual({
      branch: 'main',
      workflow: 'release',
      variables: { version: '1.4.0', dry_run: 'false', channel: 'stable' },
    });
  });

  it('keeps the chosen workflow and its inputs on another branch that has it', () => {
    const { component, http } = setup({ workflows: [MAIN, RELEASE] });
    component.chooseWorkflow('release');
    component.setInput('version', '2.0');

    component.chooseBranch('feature');
    http.expectOne((request) => request.url === '/api/repositories/repo-1/workflows' && request.params.get('ref') === 'feature').flush({ ref: 'feature', workflows: [RELEASE] });

    expect(component.workflowKey()).toBe('release');
    expect(component.inputs()['version']).toBe('2.0');
  });

  it('says when nothing starts by hand on the ref, and starts nothing', () => {
    const { component, http, el } = setup({ workflows: [{ ...MAIN, on: ['push'] }, TESTS] });

    expect(el.textContent).toContain('Aucun lancement manuel possible ici');
    component.submit();
    http.expectNone('/api/repositories/repo-1/pipelines');
  });

  it('runs the main file with variables when the server lists no workflow', () => {
    const { component, http } = setup({ workflows: 'unavailable' });

    component.submit();

    expect(http.expectOne('/api/repositories/repo-1/pipelines').request.body).toEqual({ branch: 'main', variables: {} });
  });

  it('says when a repository has no tag to run on', () => {
    const { component, fixture, el } = setup({ tags: [] });
    component.kind.set('tag');
    fixture.detectChanges();

    expect(el.textContent).toContain("Ce dépôt n'a aucun tag.");
    component.submit();
    TestBed.inject(HttpTestingController).expectNone('/api/repositories/repo-1/pipelines');
  });
});
