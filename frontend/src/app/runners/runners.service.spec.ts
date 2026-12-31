import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { provideHttpClientTesting, HttpTestingController } from '@angular/common/http/testing';
import { RunnerScope, RunnersService } from './runners.service';

describe('RunnersService', () => {
  function setup() {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting(), RunnersService] });
    return { service: TestBed.inject(RunnersService), http: TestBed.inject(HttpTestingController) };
  }

  afterEach(() => {
    TestBed.inject(HttpTestingController).verify();
  });

  it('lists runners', () => {
    const { service, http } = setup();
    let result: unknown;
    service.list().subscribe((r) => (result = r));
    const runners = [{ id: 'runner-1', name: 'ci-1', tags: ['linux'], lastHeartbeatAt: '2026-01-01T00:00:00Z', createdAt: '2026-01-01T00:00:00Z' }];
    http.expectOne({ url: '/api/admin/runners', method: 'GET' }).flush(runners);
    expect(result).toEqual(runners);
  });

  it('registers a runner', () => {
    const { service, http } = setup();
    let result: unknown;
    service.register({ kind: 'instance' }, 'ci-1', ['linux', 'docker']).subscribe((r) => (result = r));
    const req = http.expectOne({ url: '/api/admin/runners', method: 'POST' });
    expect(req.request.body).toEqual({ name: 'ci-1', tags: ['linux', 'docker'] });
    const response = { id: 'runner-1', name: 'ci-1', tags: ['linux', 'docker'], token: 'secret-token' };
    req.flush(response);
    expect(result).toEqual(response);
  });

  it('manages the runners of each scope under its own address', () => {
    const { service, http } = setup();
    const scopes: [RunnerScope, string][] = [
      [{ kind: 'instance' }, '/api/admin'],
      [{ kind: 'user' }, '/api/me'],
      [{ kind: 'group', id: 'g1' }, '/api/groups/g1'],
      [{ kind: 'repository', id: 'r1' }, '/api/repositories/r1'],
    ];
    for (const [scope, base] of scopes) {
      service.listIn(scope).subscribe();
      http.expectOne({ url: `${base}/runners`, method: 'GET' });
      service.update(scope, 'x', 'two', ['gpu']).subscribe();
      expect(http.expectOne({ url: `${base}/runners/x`, method: 'PATCH' }).request.body).toEqual({ name: 'two', tags: ['gpu'] });
      service.revoke(scope, 'x').subscribe();
      http.expectOne({ url: `${base}/runners/x`, method: 'DELETE' });
      service.newRegistrationToken(scope).subscribe();
      http.expectOne({ url: `${base}/runner-registration-token`, method: 'POST' });
      service.removeRegistrationToken(scope).subscribe();
      http.expectOne({ url: `${base}/runner-registration-token`, method: 'DELETE' });
    }
  });

  it('sets whether a repository refuses the instance\'s runners', () => {
    const { service, http } = setup();
    service.setOwnRunnersOnly('r1', true).subscribe();
    expect(http.expectOne({ url: '/api/repositories/r1/runner-settings', method: 'PUT' }).request.body).toEqual({ ownRunnersOnly: true });
  });
});
