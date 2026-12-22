import { TestBed } from '@angular/core/testing';
import { provideRouter, Router } from '@angular/router';
import { of, throwError } from 'rxjs';
import { RepositoryPipelineSchedules } from './repository-pipeline-schedules';
import { PipelineSchedule, RepositorySettingsService } from '../repository-settings.service';
import { RepositoryContextService } from '../repository-context.service';
import { createSettingsSection } from '../settings-section-testing';

const NIGHTLY: PipelineSchedule = {
  id: 's1',
  description: 'Tests de la nuit',
  cron: '30 2 * * *',
  timezone: 'Europe/Paris',
  branch: 'main',
  variables: { SUITE: 'full' },
  active: true,
  owner: { id: 'u1', username: 'carol' },
  nextRunAt: '2026-12-23T01:30:00Z',
  lastRunAt: '2026-12-22T01:30:00Z',
  lastError: null,
  lastPipeline: { id: 'p9', status: 'success' },
  createdAt: '2026-12-01T00:00:00Z',
  updatedAt: '2026-12-01T00:00:00Z',
};

describe('RepositoryPipelineSchedules', () => {
  function setup(schedules: PipelineSchedule[] = [NIGHTLY]) {
    const settingsStub = {
      listPipelineSchedules: vi.fn(() => of(schedules)),
      runPipelineSchedule: vi.fn(() => of({ id: 'p10' })),
      deletePipelineSchedule: vi.fn(() => of<void>(undefined)),
    };
    const section = createSettingsSection(RepositoryPipelineSchedules, [
      provideRouter([]),
      { provide: RepositorySettingsService, useValue: settingsStub },
    ]);
    const context = TestBed.inject(RepositoryContextService);
    context.enter('repo-1', ['florian', 'ferrisgit'], [], null);
    return { ...section, settingsStub, el: () => section.fixture.nativeElement as HTMLElement };
  }

  it('lists each schedule with its time, branch, owner and last pipeline', () => {
    const { fixture, el } = setup();
    fixture.detectChanges();

    const text = el().textContent ?? '';
    expect(text).toContain('Tests de la nuit');
    expect(text).toContain('30 2 * * *');
    expect(text).toContain('Europe/Paris');
    expect(text).toContain('main');
    expect(text).toContain('au nom de carol');
    expect(el().querySelector<HTMLAnchorElement>('.schedules__last')?.getAttribute('href')).toBe('/repositories/florian/ferrisgit/-/pipelines/p9');
  });

  it('says why the last run started nothing, and marks a paused schedule', () => {
    const { fixture, el } = setup([{ ...NIGHTLY, active: false, nextRunAt: null, lastError: "branch 'main' no longer exists" }]);
    fixture.detectChanges();

    const text = el().textContent ?? '';
    expect(text).toContain("La dernière exécution n'a lancé aucune pipeline : branch 'main' no longer exists");
    expect(text).toContain('En pause');
    expect(text).not.toContain('Prochaine');
  });

  it('shows an empty state when there is no schedule', () => {
    const { fixture, el } = setup([]);
    fixture.detectChanges();

    expect(el().textContent).toContain('Aucune programmation');
  });

  it('starts a schedule now and opens its pipeline', () => {
    const { fixture, component, settingsStub, toastStub } = setup();
    fixture.detectChanges();
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);

    component.runNow(NIGHTLY);

    expect(settingsStub.runPipelineSchedule).toHaveBeenCalledWith('repo-1', 's1');
    expect(toastStub.show).toHaveBeenCalledWith('Pipeline lancée');
    expect(navigate).toHaveBeenCalledWith(['/repositories', 'florian', 'ferrisgit', '-', 'pipelines', 'p10']);
  });

  it("gives the server's reason when a run is refused", () => {
    const { fixture, component, settingsStub, toastStub } = setup();
    fixture.detectChanges();
    settingsStub.runPipelineSchedule.mockReturnValue(throwError(() => ({ status: 400, error: { error: 'the pipeline file has no job for scheduled pipelines of this branch' } })));

    component.runNow(NIGHTLY);

    expect(toastStub.show).toHaveBeenCalledWith('the pipeline file has no job for scheduled pipelines of this branch', 'error');
  });

  it('deletes a schedule once confirmed', () => {
    const { fixture, component, settingsStub, toastStub } = setup();
    fixture.detectChanges();

    component['delete'](NIGHTLY);

    expect(settingsStub.deletePipelineSchedule).toHaveBeenCalledWith('repo-1', 's1');
    expect(toastStub.show).toHaveBeenCalledWith('Programmation supprimée');
    expect(settingsStub.listPipelineSchedules).toHaveBeenCalledTimes(2);
  });
});
