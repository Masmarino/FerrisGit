import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { PipelineSecrets, SecretUse } from './pipeline-secrets';

const text = (el: Element | null | undefined) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

describe('PipelineSecrets', () => {
  function setup(inputs: { canManage?: boolean; missing?: SecretUse[]; existing?: SecretUse[]; suggestion?: string | null } = {}) {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting()] });
    const fixture = TestBed.createComponent(PipelineSecrets);
    fixture.componentRef.setInput('repositoryId', 'repo-1');
    fixture.componentRef.setInput('canManage', inputs.canManage ?? true);
    fixture.componentRef.setInput('missing', inputs.missing ?? []);
    fixture.componentRef.setInput('existing', inputs.existing ?? []);
    fixture.componentRef.setInput('suggestion', inputs.suggestion ?? null);
    fixture.detectChanges();
    const http = TestBed.inject(HttpTestingController);
    return { fixture, http, el: fixture.nativeElement as HTMLElement };
  }

  /** What the form of the repository settings asks for when it opens. */
  function answerSettings(http: HttpTestingController): void {
    http.expectOne('/api/repositories/repo-1/ci-variables').flush([]);
    http.expectOne('/api/repositories/repo-1/protected-branches').flush([]);
  }

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('lets a maintainer manage the secrets, with the form of the repository settings', () => {
    const { http, el } = setup();
    answerSettings(http);

    expect(el.querySelector('fg-repository-ci-variables')).not.toBeNull();
  });

  it('only explains, to someone who is not a maintainer, and never asks the server for the list', () => {
    const { el } = setup({ canManage: false });

    expect(text(el)).toContain('Seul·e un·e mainteneur·euse');
    expect(el.querySelector('fg-repository-ci-variables')).toBeNull();
  });

  it('lists the secrets the jobs read and the repository lacks, and starts the form with the one asked for', () => {
    const { fixture, http, el } = setup({ missing: [{ name: 'DEPLOY_TOKEN', jobs: ['deploy'] }] });
    answerSettings(http);

    expect(text(el.querySelector('[data-missing="DEPLOY_TOKEN"]'))).toContain('lu par deploy');
    el.querySelector<HTMLButtonElement>('[data-missing="DEPLOY_TOKEN"] button')!.click();
    fixture.detectChanges();

    expect(fixture.componentInstance['chosen']()).toBe('DEPLOY_TOKEN');
  });

  it('shows where each existing secret is read, and that one is not read at all', () => {
    const { http, el } = setup({ existing: [{ name: 'A', jobs: ['build', 'deploy'] }, { name: 'B', jobs: [] }] });
    answerSettings(http);

    expect(text(el.querySelector('[data-existing="A"]'))).toContain('lu par build, deploy');
    expect(text(el.querySelector('[data-existing="B"]'))).toContain('Aucun job ne le lit');
  });

  it('tells its host when the list of secrets changed', () => {
    const { fixture, http } = setup();
    answerSettings(http);
    const changed = vi.fn();
    fixture.componentInstance.changed.subscribe(changed);

    // The inner component reports through its output: trigger it the way the host would.
    const inner = fixture.debugElement.query((d) => d.name === 'fg-repository-ci-variables').componentInstance;
    inner.changed.emit();

    expect(changed).toHaveBeenCalledTimes(1);
  });
});
