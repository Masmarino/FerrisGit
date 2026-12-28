import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { READ_ONLY_REPOSITORY } from '../read-only-repository';
import { BranchGraph as Graph, BranchLane } from '../repositories.service';
import { BranchGraph } from './branch-graph';

const commit = (sha: string, day: string) => ({ sha, message: `${sha} message`, authorName: 'noa', authorEmail: 'noa@example.com', committedAt: `2026-01-${day}T12:00:00Z` });
const open = (name: string): BranchLane => ({ name, commits: [commit(`${name}-1`, '05')], forkSha: 't1', mergeSha: null });
const graph = (...branches: BranchLane[]): Graph => ({
  defaultBranch: 'main',
  commits: [
    { ...commit('t2', '09'), tags: ['v1.0.0'] },
    { ...commit('t1', '01'), tags: [] },
  ],
  branches,
  openBranchCount: branches.filter((lane) => !lane.mergeSha).length,
});
const request = (id: string, sourceBranch: string, pipeline: string | null = null, status = 'open') => ({
  id,
  sourceBranch,
  title: `Request ${id}`,
  status,
  author: { username: 'noa' },
  createdAt: '2026-01-05T12:00:00Z',
  pipeline: pipeline ? { status: pipeline } : null,
});

describe('BranchGraph', () => {
  function setup(readOnly = false) {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([]), ...(readOnly ? [{ provide: READ_ONLY_REPOSITORY, useValue: true }] : [])],
    });
    const fixture = TestBed.createComponent(BranchGraph);
    fixture.componentRef.setInput('repositoryId', 'repo-1');
    fixture.componentRef.setInput('path', ['atelier', 'meteo']);
    fixture.detectChanges();
    const http = TestBed.inject(HttpTestingController);
    const el: HTMLElement = fixture.nativeElement;
    const answer = (url: string, body: unknown) => {
      http.expectOne(url).flush(body as never);
      fixture.detectChanges();
    };
    const labels = () =>
      Array.from(el.querySelectorAll('.branch-graph__label')).map((label) => [
        label.querySelector('a')!.textContent!.trim(),
        label.querySelector('a')!.getAttribute('href'),
        label.querySelector('.branch-graph__status')!.textContent!.trim(),
      ]);
    return { http, el, answer, labels };
  }

  const GRAPH = '/api/repositories/by-id/repo-1/graph';
  const REQUESTS = '/api/repositories/repo-1/merge-requests';

  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('names each open branch after its request, and says what awaits the reader', () => {
    const { answer, labels, el } = setup();
    answer(GRAPH, graph(open('wind'), open('cache'), open('theme'), open('draft')));
    expect(el.querySelector('svg')).toBeNull();
    answer(REQUESTS, [request('1', 'wind'), request('2', 'cache', 'success'), request('3', 'theme', 'failed')]);
    answer('/api/dashboard', { mergeRequestsToReview: [{ id: '2' }, { id: '3' }] });

    const link = (id: string) => `/repositories/atelier/meteo/-/merge-requests/${id}`;
    expect(labels()).toEqual([
      ['Request 1', link('1'), 'Demande ouverte'],
      ['Request 2', link('2'), 'À relire'],
      ['Request 3', link('3'), expect.stringContaining('Échoué')],
      ['draft', '/repositories/atelier/meteo/-/tree/draft', '1 commit'],
    ]);
    expect(el.querySelector('.branch-graph__tag')!.textContent).toBe('v1.0.0');
  });

  it('leaves out a branch whose request is over', () => {
    const { answer, labels } = setup();
    answer(GRAPH, graph(open('squashed'), open('draft')));
    answer(REQUESTS, [request('1', 'squashed', null, 'merged')]);

    expect(labels().map(([title]) => title)).toEqual(['draft']);
  });

  it('counts the open branches it does not draw', () => {
    const { answer, labels, el } = setup();
    answer(GRAPH, { ...graph(...['a', 'b', 'c', 'd', 'e', 'f'].map(open)), openBranchCount: 20 });
    answer(REQUESTS, []);

    expect(labels().length).toBe(5);
    expect(el.querySelector('.branch-graph__more')!.textContent).toContain('15 autres branches');
  });

  it('asks a visitor for no request', () => {
    const { answer, labels } = setup(true);
    answer(GRAPH, graph(open('draft')));

    expect(labels().length).toBe(1);
  });

  it('draws nothing for a history in one line, an empty repository or a failure', () => {
    const { answer, el } = setup();
    answer(GRAPH, graph());
    expect(el.querySelector('svg')).toBeNull();

    TestBed.resetTestingModule();
    const empty = setup();
    empty.answer(GRAPH, null);
    expect(empty.el.querySelector('svg')).toBeNull();

    TestBed.resetTestingModule();
    const failed = setup();
    failed.http.expectOne(GRAPH).flush('boom', { status: 500, statusText: 'Error' });
    expect(failed.el.querySelector('svg')).toBeNull();
  });
});
