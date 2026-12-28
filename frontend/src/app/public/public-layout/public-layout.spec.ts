import { Component } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { provideHttpClientTesting } from '@angular/common/http/testing';
import { Title } from '@angular/platform-browser';
import { provideRouter, Router } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { PublicLayout } from './public-layout';
import { PageTitleService } from '../../shell/page-title.service';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { PublicRepositoryContextService } from '../public-repository-context.service';

@Component({ standalone: true, template: '<p class="page">contenu</p>' })
class Page {}

const TOKEN_KEY = 'ferrisgit_token';
const text = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim();

async function setup(url = '/explore', options: { signedIn?: boolean; data?: Record<string, unknown> } = {}) {
  if (options.signedIn) {
    localStorage.setItem(TOKEN_KEY, 'a-token');
  }
  TestBed.configureTestingModule({
    providers: [
      provideHttpClient(),
      provideHttpClientTesting(),
      provideRouter([{ path: '', component: PublicLayout, data: options.data, children: [{ path: '**', component: Page }] }]),
      { provide: RepositoryContextService, useClass: PublicRepositoryContextService },
    ],
  });
  const harness = await RouterTestingHarness.create(url);
  const el = () => harness.fixture.nativeElement as HTMLElement;
  return { harness, el, router: TestBed.inject(Router) };
}

describe('PublicLayout', () => {
  afterEach(() => {
    localStorage.clear();
    document.documentElement.removeAttribute('data-theme');
  });

  it('frames the page: a header above the routed content, no sidebar', async () => {
    const { el } = await setup();

    expect(el().querySelector('header.public-layout__header')).not.toBeNull();
    expect(text(el().querySelector('main .page'))).toBe('contenu');
    expect(el().querySelector('nav')).toBeNull();
  });

  it('keeps the content in a centred column unless the route asks for the full width', async () => {
    const { el } = await setup();

    expect(el().querySelector('main')?.classList.contains('public-layout__content--full')).toBe(false);
  });

  it('lets a route fill the page with `width: full` in its data', async () => {
    const { el } = await setup('/docs', { data: { width: 'full' } });

    expect(el().querySelector('main')?.classList.contains('public-layout__content--full')).toBe(true);
  });

  it('shows the logo of the theme, linking to the catalog, which names itself', async () => {
    const { el } = await setup();

    const home = el().querySelector<HTMLAnchorElement>('a.public-layout__home')!;
    expect(home.getAttribute('href')).toBe('/explore');
    expect(home.getAttribute('aria-label')).toContain('FerrisGit');
    expect(home.querySelector('source')?.getAttribute('srcset')).toBe('Logo_horizontal_dark.png');
    expect(home.querySelector('img')?.getAttribute('src')).toBe('Logo_horizontal.png');
    expect(home.querySelector('img')?.getAttribute('alt')).toBe('');
  });

  it('offers an anonymous visitor to sign in and come back to this page', async () => {
    const { el } = await setup('/repositories/alice/hello/-/releases');

    const link = el().querySelector<HTMLAnchorElement>('.public-layout__account a')!;
    expect(text(link)).toBe('Se connecter');
    expect(link.getAttribute('href')).toBe('/login?returnUrl=%2Frepositories%2Falice%2Fhello%2F-%2Freleases');
  });

  it('keeps the return address current as the visitor moves on', async () => {
    const { el, harness } = await setup('/explore');

    await harness.navigateByUrl('/repositories/alice/hello');
    harness.fixture.detectChanges();

    expect(el().querySelector('.public-layout__account a')?.getAttribute('href')).toBe('/login?returnUrl=%2Frepositories%2Falice%2Fhello');
  });

  it.each([false, true])('links the documentation, signed in or not (%s)', async (signedIn) => {
    const { el } = await setup('/explore', { signedIn });

    const link = el().querySelector<HTMLAnchorElement>('a.public-layout__docs')!;
    expect(text(link)).toBe('Documentation');
    expect(link.getAttribute('href')).toBe('/docs');
  });

  it('links to the GitHub repository, in a new tab', async () => {
    const { el } = await setup();
    const link = el().querySelector<HTMLAnchorElement>('a.public-layout__github')!;

    expect(link.getAttribute('href')).toBe('https://github.com/Masmarino/FerrisGit');
    expect(link.getAttribute('target')).toBe('_blank');
    expect(link.getAttribute('rel')).toContain('noopener');
    expect(link.getAttribute('aria-label')).toContain('GitHub');
  });

  it('marks the documentation link as current on its pages', async () => {
    const { el } = await setup('/docs/ci-cd/reference-yaml');

    expect(el().querySelector('a.public-layout__docs')?.getAttribute('aria-current')).toBe('page');
  });

  it('offers a signed-in user their repositories instead', async () => {
    const { el } = await setup('/explore', { signedIn: true });

    const link = el().querySelector<HTMLAnchorElement>('.public-layout__account a')!;
    expect(text(link)).toBe('Mes dépôts');
    expect(link.getAttribute('href')).toBe('/repositories');
  });

  it('lets a visitor choose the theme, and shows which one is in use', async () => {
    const { el, harness } = await setup();
    const trigger = el().querySelector<HTMLButtonElement>('.public-layout__theme button')!;
    expect(trigger.getAttribute('aria-label')).toBe('Thème');

    trigger.click();
    harness.fixture.detectChanges();
    Array.from(el().querySelectorAll<HTMLButtonElement>('.public-layout__theme [role="menuitem"]'))
      .find((item) => text(item) === 'Sombre')!
      .click();
    harness.fixture.detectChanges();

    expect(document.documentElement.getAttribute('data-theme')).toBe('dark');
    expect(el().querySelector('.public-layout__theme [role="menu"]')).toBeNull();
    expect(el().querySelector('.public-layout__theme gbt-icon')?.getAttribute('name') ?? 'moon').toBe('moon');
  });

  describe('quick search', () => {
    it('is a labelled search landmark', async () => {
      const { el } = await setup();

      const form = el().querySelector('form[role="search"]')!;
      expect(form.getAttribute('aria-label')).toBe('Recherche rapide');
      const input = form.querySelector('input')!;
      expect(text(el().querySelector(`label[for="${input.id}"]`))).toBe('Rechercher un dépôt public');
      expect(input.getAttribute('maxlength')).toBe('100');
    });

    it('opens the catalog with the trimmed text', async () => {
      const { el, harness, router } = await setup('/repositories/alice/hello');
      const input = el().querySelector<HTMLInputElement>('form[role="search"] input')!;

      input.value = '  ferris ';
      input.dispatchEvent(new Event('input'));
      el().querySelector('form[role="search"]')!.dispatchEvent(new Event('submit', { cancelable: true }));
      await harness.fixture.whenStable();

      expect(router.url).toBe('/explore?q=ferris');
    });

    it('opens the whole catalog for an empty search', async () => {
      const { el, harness, router } = await setup('/explore?q=old');

      el().querySelector('form[role="search"]')!.dispatchEvent(new Event('submit', { cancelable: true }));
      await harness.fixture.whenStable();

      expect(router.url).toBe('/explore');
    });
  });

  describe('document title', () => {
    it('is "<page> · FerrisGit"', async () => {
      const { harness } = await setup();

      TestBed.inject(PageTitleService).set('Explorer');
      harness.fixture.detectChanges();

      expect(TestBed.inject(Title).getTitle()).toBe('Explorer · FerrisGit');
    });

    it('names the repository too on its pages', async () => {
      const { harness } = await setup();

      TestBed.inject(RepositoryContextService).enter('repo-1', ['alice', 'hello'], [], null);
      TestBed.inject(PageTitleService).set('Releases');
      harness.fixture.detectChanges();
      expect(TestBed.inject(Title).getTitle()).toBe('Releases · alice/hello · FerrisGit');

      TestBed.inject(PageTitleService).set('');
      harness.fixture.detectChanges();
      expect(TestBed.inject(Title).getTitle()).toBe('alice/hello · FerrisGit');
    });
  });
});
