import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { LanguageService } from '../shared/i18n/language.service';
import { ThemeService } from '../shared/theme/theme.service';
import { Me, MeService } from './me.service';

const ME: Me = { id: 'u1', username: 'alice', email: 'alice@example.com', isAdmin: false, createdAt: '2026-01-01T00:00:00Z', language: null, theme: null };

describe('MeService', () => {
  afterEach(() => {
    localStorage.clear();
    document.documentElement.removeAttribute('data-theme');
  });

  function setup() {
    const languages = { adopt: vi.fn(() => Promise.resolve()), choose: vi.fn(() => Promise.resolve()) };
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), { provide: LanguageService, useValue: languages }],
    });
    return { me: TestBed.inject(MeService), http: TestBed.inject(HttpTestingController), languages };
  }

  it("switches to the account's language once the account is read, and keeps the browser's while it has none", () => {
    const { me, http, languages } = setup();

    me.load();
    http.expectOne('/api/auth/me').flush(ME);
    expect(me.language()).toBeNull();
    expect(languages.adopt).not.toHaveBeenCalled();

    me.load();
    http.expectOne('/api/auth/me').flush({ ...ME, language: 'de' });
    expect(me.language()).toBe('de');
    expect(languages.adopt).toHaveBeenCalledWith('de');
  });

  it('ignores a language the interface no longer has', () => {
    const { me, http, languages } = setup();

    me.load();
    http.expectOne('/api/auth/me').flush({ ...ME, language: 'pt' });

    expect(me.language()).toBeNull();
    expect(languages.adopt).not.toHaveBeenCalled();
  });

  it('saves the language on the account, then switches to it; null goes back to the browser', () => {
    const { me, http, languages } = setup();

    me.updateLanguage('en').subscribe();
    const save = http.expectOne('/api/auth/me/language');
    expect(save.request.method).toBe('PUT');
    expect(save.request.body).toEqual({ language: 'en' });
    expect(languages.adopt).not.toHaveBeenCalled();
    save.flush({ ...ME, language: 'en' });
    expect(languages.adopt).toHaveBeenCalledWith('en');

    me.updateLanguage(null).subscribe();
    const clear = http.expectOne('/api/auth/me/language');
    expect(clear.request.body).toEqual({ language: null });
    clear.flush(ME);
    expect(me.language()).toBeNull();
    expect(languages.choose).toHaveBeenCalledWith(null);
  });

  it("switches to the account's theme, the system's included, and keeps the browser's while it has none", () => {
    const { me, http } = setup();
    const themes = TestBed.inject(ThemeService);
    themes.choose('dark');
    const read = (theme: string | null) => {
      me.load();
      http.expectOne('/api/auth/me').flush({ ...ME, theme });
      return themes.choice();
    };

    expect(read(null)).toBe('dark');
    expect(read('light')).toBe('light');
    expect(read('sepia')).toBe('light');
    // Another device went back to the system's theme.
    expect(read('system')).toBe('system');
  });

  it('saves the theme on the account', () => {
    const { me, http } = setup();

    me.updateTheme('dark').subscribe();

    const save = http.expectOne('/api/auth/me/theme');
    expect(save.request.method).toBe('PUT');
    expect(save.request.body).toEqual({ theme: 'dark' });
  });
});
