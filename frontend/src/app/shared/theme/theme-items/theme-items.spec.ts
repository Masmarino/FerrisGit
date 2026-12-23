import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { of, throwError } from 'rxjs';
import { AuthService } from '../../../auth/auth.service';
import { MeService } from '../../../shell/me.service';
import { ThemeService } from '../theme.service';
import { ThemeItems } from './theme-items';

describe('ThemeItems', () => {
  afterEach(() => {
    localStorage.clear();
    document.documentElement.removeAttribute('data-theme');
  });

  function setup(signedIn: boolean) {
    const me = { updateTheme: vi.fn(() => of({})) };
    const toast = { show: vi.fn() };
    TestBed.configureTestingModule({
      providers: [
        { provide: AuthService, useValue: { isAuthenticated: signal(signedIn) } },
        { provide: MeService, useValue: me },
        { provide: GbtToastService, useValue: toast },
      ],
    });
    const fixture = TestBed.createComponent(ThemeItems);
    fixture.detectChanges();
    const el = fixture.nativeElement as HTMLElement;
    const items = () => Array.from(el.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'));
    const pick = (label: string) => {
      items().find((item) => item.textContent?.trim() === label)!.click();
      fixture.detectChanges();
    };
    const current = () => items().filter((item) => item.getAttribute('aria-current') === 'true').map((item) => item.textContent?.trim());
    return { el, items, pick, current, me, toast, themes: TestBed.inject(ThemeService) };
  }

  it('is a named group of three themes, the one in use marked with more than a colour', () => {
    const { el, items, current } = setup(false);

    expect(el.getAttribute('role')).toBe('group');
    expect(el.getAttribute('aria-label')).toBe('Thème');
    expect(items().map((item) => item.textContent?.trim())).toEqual(['Système', 'Clair', 'Sombre']);
    expect(current()).toEqual(['Système']);
    expect(el.querySelectorAll('.theme-items__check')).toHaveLength(1);
  });

  it("keeps a visitor's choice in the browser only", () => {
    const { pick, current, me, themes } = setup(false);

    pick('Sombre');

    expect(themes.choice()).toBe('dark');
    expect(current()).toEqual(['Sombre']);
    expect(me.updateTheme).not.toHaveBeenCalled();
  });

  it("saves a signed-in reader's choice on the account too, once", () => {
    const { pick, me } = setup(true);

    pick('Clair');
    pick('Clair');

    expect(me.updateTheme).toHaveBeenCalledExactlyOnceWith('light');
  });

  it('keeps the theme here and says so when the account could not save it', () => {
    const { pick, me, toast, themes } = setup(true);
    me.updateTheme.mockReturnValue(throwError(() => ({ status: 500 })));

    pick('Sombre');

    expect(themes.choice()).toBe('dark');
    expect(toast.show).toHaveBeenCalledWith("Impossible d'enregistrer le thème sur votre compte.", 'error');
  });
});
