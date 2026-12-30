import { provideHttpClient } from '@angular/common/http';
import { Component, LOCALE_ID, inject } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { App } from './app';
import { AuthService } from './auth/auth.service';
import { setActiveLanguage } from './shared/i18n/translator';

@Component({ template: '<p class="locale">{{ locale }}</p>' })
class ShowsLocale {
  readonly locale = inject(LOCALE_ID);
}

describe('App', () => {
  it('signs out with the other tabs, and not when they change something else', async () => {
    localStorage.setItem('ferrisgit_token', 'jwt');
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideRouter([{ path: '**', component: ShowsLocale }])],
    });
    const fixture = TestBed.createComponent(App);
    const router = TestBed.inject(Router);
    await router.navigateByUrl('/account');

    window.dispatchEvent(new StorageEvent('storage', { key: 'theme' }));
    await fixture.whenStable();
    expect(router.url).toBe('/account');

    localStorage.removeItem('ferrisgit_token');
    window.dispatchEvent(new StorageEvent('storage', { key: 'ferrisgit_token' }));
    await fixture.whenStable();
    expect(TestBed.inject(AuthService).isAuthenticated()).toBe(false);
    expect(router.url).toContain('/login');
  });

  it('rebuilds the page when the language changes, so that it formats in the new locale', async () => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideRouter([{ path: '**', component: ShowsLocale }])],
    });
    const fixture = TestBed.createComponent(App);
    await TestBed.inject(Router).navigateByUrl('/');
    await fixture.whenStable();
    const shown = () => (fixture.nativeElement as HTMLElement).querySelector('.locale')?.textContent;
    expect(shown()).toBe('fr-FR');

    setActiveLanguage('en');
    await fixture.whenStable();

    expect(shown()).toBe('en-US');
  });
});
