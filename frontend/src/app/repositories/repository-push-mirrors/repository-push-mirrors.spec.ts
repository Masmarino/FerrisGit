import { LOCALE_ID } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { PushMirror } from '../repository-settings.service';
import { RepositoryPushMirrors } from './repository-push-mirrors';

const working: PushMirror = {
  id: 'm1',
  url: 'https://github.com/team/app.git',
  username: 'bot',
  hasPassword: true,
  branches: ['main'],
  tags: ['v*'],
  releasesOnly: false,
  forcePush: false,
  active: true,
  lastRunAt: '2026-12-20T10:00:00Z',
  lastSuccessAt: '2026-12-20T10:00:00Z',
  lastError: null,
  createdAt: '2026-12-01T00:00:00Z',
  updatedAt: '2026-12-01T00:00:00Z',
};
const failing: PushMirror = {
  ...working,
  id: 'm2',
  url: 'https://git.example.com/app.git',
  releasesOnly: true,
  lastError: 'the remote refused main (the remote has diverged: [rejected] (non-fast-forward))',
};

describe('RepositoryPushMirrors', () => {
  function setup(mirrors: PushMirror[]) {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), { provide: LOCALE_ID, useValue: 'fr' }] });
    const fixture = TestBed.createComponent(RepositoryPushMirrors);
    fixture.componentRef.setInput('repositoryId', 'r1');
    fixture.detectChanges();
    const http = TestBed.inject(HttpTestingController);
    http.expectOne('/api/repositories/r1/push-mirrors').flush(mirrors);
    fixture.detectChanges();
    return { fixture, component: fixture.componentInstance, http, el: fixture.nativeElement as HTMLElement };
  }

  it('says when there is no mirror yet', () => {
    const { el } = setup([]);
    expect(el.textContent).toContain('Aucun miroir');
  });

  it('shows each mirror, what it follows, and why the last push failed', () => {
    const { el } = setup([working, failing]);
    const rows = Array.from(el.querySelectorAll('.mirrors__item'));
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain('https://github.com/team/app.git');
    expect(rows[0].textContent).toContain('main, tag v*');
    expect(rows[0].textContent).toContain('à chaque push');
    expect(rows[1].textContent).toContain('aux releases');
    expect(rows[1].textContent).toContain('En échec');
    expect(rows[1].textContent).toContain('the remote has diverged');
    expect(el.textContent).not.toContain('s3cret');
  });

  it('pushes now, once, and shows the new result', () => {
    const { component, http, fixture, el } = setup([working]);
    component.sync(working);
    component.sync(working);
    const request = http.expectOne('/api/repositories/r1/push-mirrors/m1/sync');
    expect(request.request.method).toBe('POST');
    request.flush({ ...working, lastError: 'the push failed: could not resolve host' });
    http.expectOne('/api/repositories/r1/push-mirrors').flush([{ ...working, lastError: 'the push failed: could not resolve host' }]);
    fixture.detectChanges();
    expect(el.textContent).toContain('could not resolve host');
  });
});
