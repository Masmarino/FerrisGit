import { TestBed } from '@angular/core/testing';
import { PipelineJob } from './pipeline-job';
import { activeStageIndex, groupByStage } from '../pipeline-helpers';
import { JobSummary } from '../pipelines.service';

const job = (id: string, stage: string, status: JobSummary['status'], extra: Partial<JobSummary> = {}): JobSummary => ({
  id,
  stage,
  name: id,
  status,
  needs: [],
  tags: [],
  logs: '',
  createdAt: '2026-01-01T00:00:00Z',
  startedAt: null,
  finishedAt: null,
  ...extra,
});

function setup(target: JobSummary) {
  const jobs = [job('hello', 'prepare', 'success'), target];
  const groups = groupByStage(jobs);
  const fixture = TestBed.createComponent(PipelineJob);
  fixture.componentRef.setInput('job', target);
  fixture.componentRef.setInput('groups', groups);
  fixture.componentRef.setInput('activeStageIndex', activeStageIndex(groups));
  fixture.componentRef.setInput('now', Date.parse('2026-01-01T00:01:00Z'));
  fixture.detectChanges();
  return fixture;
}

describe('PipelineJob', () => {
  it('shows the job name, status and duration', () => {
    const el = setup(job('app-health', 'check', 'running', { startedAt: '2026-01-01T00:00:00Z' })).nativeElement as HTMLElement;
    expect(el.querySelector('h2')?.textContent).toContain('app-health');
    expect(el.textContent).toContain('En cours');
    expect(el.querySelector('.pipeline-job__duration')?.textContent).toContain('1m 0s');
  });

  it.each([
    ['success', 'Réussi'],
    ['failed', 'Échoué'],
    ['canceled', 'Annulé'],
    ['running', 'En cours'],
    ['pending', 'En attente'],
  ] as const)('puts the status glyph of a %s job in the heading, named "%s" for screen readers', (status, label) => {
    const el = setup(job('app-health', 'check', status)).nativeElement as HTMLElement;
    const glyph = el.querySelector('h2 gbt-job-status');
    expect(glyph?.getAttribute('data-status')).toBe(status);
    expect(glyph?.querySelector('.sr-only')?.textContent?.trim()).toBe(label);
  });

  it('shows a skipped job as "Ignoré", with the cross glyph, and says why there are no logs', () => {
    const el = setup(job('deploy', 'report', 'skipped')).nativeElement as HTMLElement;
    const glyph = el.querySelector('h2 gbt-job-status');
    expect(glyph?.getAttribute('data-status')).toBe('canceled');
    expect(glyph?.querySelector('.sr-only')?.textContent?.trim()).toBe('Ignoré');
    expect(el.querySelector('.pipeline-job__meta')?.textContent).toContain('Ignoré');
    expect(el.querySelector('.pipeline-job__duration')?.textContent?.trim()).toBe('ignoré');
    expect(el.querySelector('.pipeline-job__logs')?.textContent).toContain("n'a pas démarré");
  });

  it('keeps the usual placeholder for a job that has no logs yet', () => {
    const el = setup(job('app-health', 'check', 'pending')).nativeElement as HTMLElement;
    expect(el.querySelector('.pipeline-job__logs')?.textContent).toContain('(pas encore de logs)');
  });

  it('says that the log was deleted by the retention, with the date, instead of "no logs yet"', () => {
    const el = setup(job('a', 'check', 'success', { logs: '', logsPurgedAt: '2026-03-12T12:00:00Z' })).nativeElement as HTMLElement;

    const text = el.querySelector('.pipeline-job__logs')?.textContent ?? '';
    expect(text).toContain('Journal supprimé le 12 mars 2026');
    expect(text).toContain('rétention');
    expect(text).not.toContain('(pas encore de logs)');
  });

  it('keeps showing the log when there is one, even if a purge date is set', () => {
    const el = setup(job('a', 'check', 'success', { logs: 'still here', logsPurgedAt: null })).nativeElement as HTMLElement;

    expect(el.querySelector('.pipeline-job__logs')?.textContent).toContain('still here');
  });

  describe('artifacts', () => {
    const kept = { sizeBytes: 1_572_864, createdAt: '2026-01-01T00:01:00Z', expiresAt: '2026-01-31T00:01:00Z' };

    it('offers the archive with its size and how long it is kept, and asks for it on click', () => {
      const fixture = setup(job('build', 'check', 'success', { finishedAt: '2026-01-01T00:01:00Z', artifactPaths: ['dist/'], artifacts: kept }));
      const el = fixture.nativeElement as HTMLElement;
      const requested = vi.fn();
      fixture.componentInstance.artifactsRequested.subscribe(requested);

      const block = el.querySelector('.pipeline-job__artifacts');
      // The size and the date put non-breaking spaces between their parts.
      const shown = block?.textContent?.replace(/\s+/g, ' ');
      expect(shown).toContain('Télécharger les artefacts (1,5 Mio)');
      expect(shown).toContain("Gardés jusqu'au 31 janvier 2026");
      (block?.querySelector('button') as HTMLButtonElement).click();
      expect(requested).toHaveBeenCalledTimes(1);
    });

    it('says when a finished job that keeps artifacts has none, and says nothing for a job that keeps none', () => {
      const gone = setup(job('build', 'check', 'success', { finishedAt: '2026-01-01T00:01:00Z', artifactPaths: ['dist/'], artifacts: null })).nativeElement as HTMLElement;
      expect(gone.querySelector('.pipeline-job__artifacts-none')?.textContent).toContain('Aucun artefact');
      expect(gone.querySelector('.pipeline-job__artifacts')).toBeNull();

      const running = setup(job('build', 'check', 'running', { artifactPaths: ['dist/'] })).nativeElement as HTMLElement;
      expect(running.querySelector('[data-artifacts]')).toBeNull();
      const none = setup(job('lint', 'check', 'success', { finishedAt: '2026-01-01T00:01:00Z' })).nativeElement as HTMLElement;
      expect(none.querySelector('[data-artifacts]')).toBeNull();
    });
  });

  it('lists the jobs it depends on', () => {
    const el = setup(job('summary', 'report', 'pending', { needs: ['a', 'b'] })).nativeElement as HTMLElement;
    expect(el.querySelector('.pipeline-job__needs')?.textContent).toContain('a, b');
  });

  it('selects the stepper step of the job stage and emits the stage on click', () => {
    const fixture = setup(job('app-health', 'check', 'running'));
    const steps = fixture.nativeElement.querySelectorAll('.gbt-stepper__step');
    expect(steps[1].hasAttribute('data-selected')).toBe(true);
    const emitted: string[] = [];
    fixture.componentInstance.stageSelected.subscribe((s) => emitted.push(s));
    (fixture.nativeElement.querySelectorAll('.gbt-stepper__button')[0] as HTMLButtonElement).click();
    expect(emitted).toEqual(['prepare']);
  });

  it('renders the logs, or a placeholder when empty', () => {
    expect(setup(job('a', 'check', 'success', { logs: 'hello\nworld' })).nativeElement.querySelector('.pipeline-job__logs').textContent).toContain('hello');
    expect(setup(job('b', 'check', 'pending')).nativeElement.querySelector('.pipeline-job__logs').textContent).toContain('(pas encore de logs)');
  });

  it('says why the job stays pending when no runner can take it', () => {
    const logs = (tags: string[]) => setup(job('b', 'check', 'pending', { tags, noMatchingRunner: true })).nativeElement.querySelector('.pipeline-job__logs').textContent;
    expect(logs(['macos', 'arm'])).toContain('ne porte toutes les étiquettes de ce job : macos, arm.');
    expect(logs([])).toContain('Aucun runner ne sert ce dépôt.');
    const withoutImage = setup(job('c', 'check', 'pending', { tags: ['macos'], image: null, noMatchingRunner: true }));
    expect(withoutImage.nativeElement.querySelector('.pipeline-job__logs').textContent).toContain('un runner qui exécute les jobs sur sa machine et porte toutes ses étiquettes : macos.');
  });

  it('exposes the logs as a named, focusable region', () => {
    const logs = setup(job('app-health', 'check', 'running', { logs: 'x' })).nativeElement.querySelector('.pipeline-job__logs') as HTMLElement;
    expect(logs.getAttribute('role')).toBe('region');
    expect(logs.getAttribute('aria-label')).toBe('Logs de app-health');
    expect(logs.getAttribute('tabindex')).toBe('0');
  });

  it('stops following the bottom once the user scrolls up, and resumes when back at the bottom', () => {
    const fixture = setup(job('a', 'check', 'running', { logs: 'x' }));
    const component = fixture.componentInstance as unknown as { follow(): boolean; onScroll(el: { scrollHeight: number; scrollTop: number; clientHeight: number }): void };
    expect(component.follow()).toBe(true);
    component.onScroll({ scrollHeight: 1000, scrollTop: 0, clientHeight: 100 });
    expect(component.follow()).toBe(false);
    component.onScroll({ scrollHeight: 1000, scrollTop: 900, clientHeight: 100 });
    expect(component.follow()).toBe(true);
  });
  describe('log following', () => {
    const logsOf = (fixture: ReturnType<typeof setup>) => fixture.nativeElement.querySelector('.pipeline-job__logs') as HTMLElement;
    const stubGeometry = (el: HTMLElement) => {
      Object.defineProperty(el, 'scrollHeight', { value: 1000, configurable: true });
      Object.defineProperty(el, 'clientHeight', { value: 100, configurable: true });
    };
    const update = (fixture: ReturnType<typeof setup>, next: JobSummary) => {
      fixture.componentRef.setInput('job', next);
      fixture.detectChanges();
    };

    it('scrolls to the bottom when a running job receives new logs', () => {
      const fixture = setup(job('a', 'check', 'running', { logs: 'x' }));
      const el = logsOf(fixture);
      stubGeometry(el);
      update(fixture, job('a', 'check', 'running', { logs: 'x\ny' }));
      expect(el.scrollTop).toBe(1000);
    });

    it('does not scroll a job that is not running', () => {
      const fixture = setup(job('a', 'check', 'success', { logs: 'x' }));
      const el = logsOf(fixture);
      stubGeometry(el);
      update(fixture, job('a', 'check', 'success', { logs: 'x\ny' }));
      expect(el.scrollTop).toBe(0);
    });

    it('resets following when switching to another job', () => {
      const fixture = setup(job('a', 'check', 'running', { logs: 'x' }));
      const component = fixture.componentInstance as unknown as { follow(): boolean; onScroll(el: { scrollHeight: number; scrollTop: number; clientHeight: number }): void };
      const el = logsOf(fixture);
      stubGeometry(el);
      component.onScroll({ scrollHeight: 1000, scrollTop: 0, clientHeight: 100 });
      expect(component.follow()).toBe(false);
      update(fixture, job('b', 'check', 'running', { logs: 'z' }));
      expect(component.follow()).toBe(true);
      expect(el.scrollTop).toBe(1000);
    });
  });
});
