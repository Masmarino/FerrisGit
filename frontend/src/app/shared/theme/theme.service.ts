import { DOCUMENT } from '@angular/common';
import { Injectable, inject, signal } from '@angular/core';

/** `system` follows the device's setting, live. */
export type ThemeChoice = 'system' | 'light' | 'dark';

export const THEME_CHOICES: readonly ThemeChoice[] = ['system', 'light', 'dark'];

/** Also read by `public/theme.js`, before the app starts. */
export const THEME_STORAGE_KEY = 'ferrisgit_theme';

export function isThemeChoice(value: unknown): value is ThemeChoice {
  return THEME_CHOICES.includes(value as ThemeChoice);
}

function storedTheme(): ThemeChoice {
  try {
    const stored = localStorage.getItem(THEME_STORAGE_KEY);
    return isThemeChoice(stored) ? stored : 'system';
  } catch {
    return 'system';
  }
}

/**
 * The interface's theme: `data-theme` on the root element forces light or dark, and its absence leaves the styles to
 * the system's setting. The choice is kept in this browser, where `public/theme.js` applies it before the first paint.
 */
@Injectable({ providedIn: 'root' })
export class ThemeService {
  private readonly root = inject(DOCUMENT).documentElement;
  private readonly chosen = signal(storedTheme());

  readonly choice = this.chosen.asReadonly();

  choose(choice: ThemeChoice): void {
    this.chosen.set(choice);
    if (choice === 'system') {
      this.root.removeAttribute('data-theme');
    } else {
      this.root.setAttribute('data-theme', choice);
    }
    try {
      localStorage.setItem(THEME_STORAGE_KEY, choice);
    } catch {
      // Storage can be off (private window, blocked site data): the choice then lasts for this visit only.
    }
  }
}
