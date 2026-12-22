import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { provideHttpClient } from '@angular/common/http';
import { TestBed } from '@angular/core/testing';
import { LOCALE_ID } from '@angular/core';
import { PushMirror } from '../repository-settings.service';
import { PushMirrorForm, patternsOf } from './push-mirror-form';

const MIRROR: PushMirror = {
  id: 'm1',
  url: 'https://git.example.com/team/app.git',
  username: 'bot',
  hasPassword: true,
  branches: ['main', 'release/*'],
  tags: ['v*'],
  releasesOnly: false,
  forcePush: false,
  active: true,
  lastRunAt: null,
  lastSuccessAt: null,
  lastError: null,
  createdAt: '2026-12-01T00:00:00Z',
  updatedAt: '2026-12-01T00:00:00Z',
};

function setup(mirror: PushMirror | null = null) {
  TestBed.configureTestingModule({
    providers: [provideHttpClient(), provideHttpClientTesting(), { provide: LOCALE_ID, useValue: 'fr' }],
  });
  const fixture = TestBed.createComponent(PushMirrorForm);
  fixture.componentRef.setInput('repositoryId', 'r1');
  fixture.componentRef.setInput('mirror', mirror);
  fixture.detectChanges();
  return { fixture, component: fixture.componentInstance, http: TestBed.inject(HttpTestingController) };
}

describe('patternsOf', () => {
  it('splits on commas and spaces, and drops the empty ones', () => {
    expect(patternsOf(' main,  release/* ,, v*')).toEqual(['main', 'release/*', 'v*']);
    expect(patternsOf('  ')).toEqual([]);
  });
});

describe('PushMirrorForm', () => {
  it('creates a mirror with its password and patterns', () => {
    const { component, http } = setup();
    const saved: PushMirror[] = [];
    component.saved.subscribe((m) => saved.push(m));
    component.url.set(' https://git.example.com/team/app.git ');
    component.username.set('bot');
    component.password.set('s3cret');
    component.branches.set('main');
    component.tags.set('v*');
    component.submit();

    const request = http.expectOne('/api/repositories/r1/push-mirrors');
    expect(request.request.method).toBe('POST');
    expect(request.request.body).toEqual({
      url: 'https://git.example.com/team/app.git',
      username: 'bot',
      password: 's3cret',
      branches: ['main'],
      tags: ['v*'],
      releasesOnly: false,
      forcePush: false,
      active: true,
    });
    request.flush(MIRROR);
    expect(saved).toEqual([MIRROR]);
  });

  it('keeps the stored password when the field is left empty, and sends none', () => {
    const { component, http } = setup(MIRROR);
    expect(component.branches()).toBe('main, release/*');
    component.submit();
    const request = http.expectOne('/api/repositories/r1/push-mirrors/m1');
    expect(request.request.method).toBe('PUT');
    expect('password' in request.request.body).toBe(false);
  });

  it('asks for the password again before sending a stored one to a new address', () => {
    const { component, http } = setup(MIRROR);
    component.url.set('https://elsewhere.example.com/app.git');
    component.submit();
    http.expectNone('/api/repositories/r1/push-mirrors/m1');
    component.password.set('n3w');
    component.submit();
    expect(http.expectOne('/api/repositories/r1/push-mirrors/m1').request.body.password).toBe('n3w');
  });

  it('removes the password when asked to', () => {
    const { component, http } = setup(MIRROR);
    component.clearPassword.set(true);
    component.submit();
    expect(http.expectOne('/api/repositories/r1/push-mirrors/m1').request.body.password).toBe('');
  });

  it('needs a pattern, and a tag pattern to publish releases only', () => {
    const { component, http } = setup();
    component.url.set('https://git.example.com/a.git');
    component.branches.set('');
    component.submit();
    component.branches.set('main');
    component.releasesOnly.set(true);
    component.submit();
    http.expectNone('/api/repositories/r1/push-mirrors');
  });

  it("shows the server's reason when it refuses", () => {
    const { component, http } = setup();
    component.url.set('https://127.0.0.1/a.git');
    component.submit();
    http
      .expectOne('/api/repositories/r1/push-mirrors')
      .flush({ error: "the host '127.0.0.1' is in the server's own network" }, { status: 400, statusText: 'Bad Request' });
    expect(component.error()).toBe("the host '127.0.0.1' is in the server's own network");
  });
});
