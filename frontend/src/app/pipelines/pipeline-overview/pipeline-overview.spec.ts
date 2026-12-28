import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { at, failedParallelB, hello, appHealth, makeJob, NOW, parallelA, skippedSummary } from '../pipeline-story-fixtures';
import { PipelineDetail } from '../pipelines.service';
import { PipelineOverview } from './pipeline-overview';

const failed: PipelineDetail = { id: 'p1', commitSha: 'abc', status: 'failed', createdAt: at(0), finishedAt: at(64), triggeredBy: null, commitMessage: null, error: null, jobs: [hello, appHealth, parallelA, failedParallelB, skippedSummary] };

function setup(pipeline: PipelineDetail, inputs: Record<string, unknown> = {}) {
  TestBed.configureTestingModule({ providers: [provideRouter([])] });
  const fixture = TestBed.createComponent(PipelineOverview);
  fixture.componentRef.setInput('pipeline', pipeline);
  fixture.componentRef.setInput('path', ['acme', 'widget']);
  fixture.componentRef.setInput('now', NOW);
  Object.entries(inputs).forEach(([name, value]) => fixture.componentRef.setInput(name, value));
  fixture.detectChanges();
  return { fixture, el: fixture.nativeElement as HTMLElement };
}

const row = (el: HTMLElement, name: string) => [...el.querySelectorAll('.pipeline-timeline__row')].find((item) => item.querySelector('.pipeline-timeline__name')?.textContent === name)!;
const bar = (el: HTMLElement, name: string) => row(el, name).querySelector<HTMLElement>('.pipeline-timeline__bar');

describe('PipelineOverview', () => {
  it('places each job on one scale, with its duration', () => {
    const { el } = setup(failed);

    expect(parseFloat(bar(el, 'hello')!.style.marginLeft)).toBe(0);
    expect(parseFloat(bar(el, 'parallel-a')!.style.marginLeft)).toBeGreaterThan(parseFloat(bar(el, 'app-health')!.style.width));
    expect(row(el, 'parallel-b').textContent).toContain('46s');
    expect(row(el, 'summary').textContent).toContain('Bloqué par parallel-b');
    expect([...el.querySelectorAll('.pipeline-timeline__stage')].map((stage) => stage.textContent)).toEqual(['prepare', '', 'check', '', 'report']);
  });

  it('says which jobs made it last', () => {
    expect(setup(failed).el.querySelector('.pipeline-overview__remark')?.textContent).toContain('app-health puis parallel-b font toute la durée.');
  });

  it('says how long a running pipeline still has, from those before', () => {
    const { finishedAt, ...rest } = failed;
    const running: PipelineDetail = { ...rest, status: 'running', finishedAt: null };
    const past = [{ ...failed, id: 'p0', status: 'success' as const, finishedAt: at(180) }];

    expect(finishedAt).not.toBeNull();
    expect(setup(running, { past }).el.querySelector('.pipeline-overview__remark')?.textContent).toBe('Reste environ 1m 0s');
  });

  it('keeps the jobs of the pipeline it runs again off the scale', () => {
    const { el } = setup({ ...failed, createdAt: at(15), rerunOf: 'p0' });

    expect(bar(el, 'hello')).toBeNull();
    expect(row(el, 'hello').textContent).toContain('repris, 7s');
    expect(parseFloat(bar(el, 'parallel-a')!.style.marginLeft)).toBe(0);
  });

  it('asks to start a manual job, only for who can', () => {
    const waiting = { ...failed, status: 'success' as const, jobs: [hello, makeJob({ id: 'm', stage: 'deploy', name: 'release', status: 'manual' })] };
    const { fixture, el } = setup(waiting, { canPlay: true });
    const requested: string[] = [];
    fixture.componentInstance.playRequested.subscribe((id) => requested.push(id));

    row(el, 'release').querySelector('button')!.click();
    expect(requested).toEqual(['m']);

    TestBed.resetTestingModule();
    expect(row(setup(waiting).el, 'release').querySelector('button')).toBeNull();
  });

  it('shows what each job waits for instead, and brings out the links of the pointed one', () => {
    const { fixture, el } = setup(failed, { selectedJobId: 'job-4' });
    [...el.querySelectorAll('button')].find((button) => button.textContent?.trim() === 'Dépendances')!.click();
    fixture.detectChanges();

    const cards = [...el.querySelectorAll<HTMLAnchorElement>('.pipeline-graph__job')];
    expect(el.querySelector('fg-pipeline-timeline')).toBeNull();
    expect(cards).toHaveLength(5);
    expect(cards.find((card) => card.getAttribute('aria-current'))?.textContent).toContain('parallel-b');
    expect(cards.at(-1)!.textContent).toContain('Dépend de : parallel-a, parallel-b');
    expect(el.querySelectorAll('.pipeline-graph__links path')).toHaveLength(5);

    cards.at(-1)!.dispatchEvent(new MouseEvent('mouseenter'));
    fixture.detectChanges();
    expect(el.querySelectorAll('.pipeline-graph__link--pointed')).toHaveLength(2);
  });
});
