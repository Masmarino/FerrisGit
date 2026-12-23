import { TestBed } from '@angular/core/testing';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { THEME_STORAGE_KEY, ThemeService } from './theme.service';

const root = document.documentElement;
const themeScript = readFileSync(join(process.cwd(), 'public', 'theme.js'), 'utf8');

/** What the browser does on a reload, before the app starts. */
function reload(): void {
  root.removeAttribute('data-theme');
  new Function(themeScript)();
}

describe('ThemeService', () => {
  afterEach(() => {
    localStorage.clear();
    root.removeAttribute('data-theme');
    vi.restoreAllMocks();
  });

  it('follows the system until a theme is chosen', () => {
    reload();
    expect(root.hasAttribute('data-theme')).toBe(false);
    expect(TestBed.inject(ThemeService).choice()).toBe('system');
  });

  it.each(['light', 'dark'] as const)('applies %s at once, and again before the app starts on the next load', (theme) => {
    TestBed.inject(ThemeService).choose(theme);
    expect(root.getAttribute('data-theme')).toBe(theme);

    reload();
    expect(root.getAttribute('data-theme')).toBe(theme);
    TestBed.resetTestingModule();
    expect(TestBed.inject(ThemeService).choice()).toBe(theme);
  });

  it('goes back to the system, for the next load too', () => {
    const service = TestBed.inject(ThemeService);
    service.choose('dark');
    service.choose('system');
    expect(service.choice()).toBe('system');
    expect(root.hasAttribute('data-theme')).toBe(false);

    reload();
    expect(root.hasAttribute('data-theme')).toBe(false);
  });

  it('ignores a stored value that is no theme', () => {
    localStorage.setItem(THEME_STORAGE_KEY, 'sepia');
    reload();
    expect(root.hasAttribute('data-theme')).toBe(false);
    expect(TestBed.inject(ThemeService).choice()).toBe('system');
  });

  it('still switches when the browser refuses to store', () => {
    const refuse = () => {
      throw new Error('blocked');
    };
    vi.spyOn(localStorage, 'getItem').mockImplementation(refuse);
    vi.spyOn(localStorage, 'setItem').mockImplementation(refuse);

    reload();
    const service = TestBed.inject(ThemeService);
    expect(service.choice()).toBe('system');
    service.choose('dark');
    expect(root.getAttribute('data-theme')).toBe('dark');
  });

  it('is loaded by the page before anything is drawn: in the head, neither deferred nor a module', () => {
    const page = new DOMParser().parseFromString(readFileSync(join(process.cwd(), 'src', 'index.html'), 'utf8'), 'text/html');
    const script = page.head.querySelector('script')!;
    expect(script.getAttribute('src')).toBe('/theme.js');
    expect(script.getAttributeNames()).toEqual(['src']);
  });
});
