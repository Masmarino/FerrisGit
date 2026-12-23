// Storybook-only helpers for page-level stories and layout building blocks.
import { inject, provideAppInitializer } from '@angular/core';
import { applicationConfig, componentWrapperDecorator } from '@storybook/angular-vite';
import { provideFerrisgitIcons } from '../register-icons';
import { ThemeChoice, ThemeService } from '../theme/theme.service';

// Environment providers only work in `applicationConfig`.
export const withFerrisgitIcons = applicationConfig({ providers: [provideFerrisgitIcons()] });

/** Reproduces the app shell's content area (page padding and background). Use with `layout: 'fullscreen'`. */
export const inShellContentArea = componentWrapperDecorator(
  (story) => `<div style="box-sizing: border-box; min-height: 100vh; padding: 1rem; background: var(--bg-panel);">${story}</div>`,
);

/** A 375px frame whatever the Storybook viewport, since `gbt-page-layout` follows its own width (container query). */
export const atPhoneWidth = componentWrapperDecorator((story) => `<div style="max-width: 375px; margin: 0 auto;">${story}</div>`);

// Dates relative to now, so "il y a 5 min" never turns into an absolute date.
export const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
export const hoursAgo = (hours: number) => minutesAgo(hours * 60);
export const daysAgo = (days: number) => minutesAgo(days * 24 * 60);

/** Opens the story in `theme`, as the app does. The preview starts every story with the toolbar's theme. */
export const inTheme = (theme: ThemeChoice) => applicationConfig({ providers: [provideAppInitializer(() => inject(ThemeService).choose(theme))] });

/** Renders the story in dark mode whatever the system and the toolbar say. */
export const inDarkTheme = inTheme('dark');
