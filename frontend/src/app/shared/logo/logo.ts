import { Component, computed, inject, input } from '@angular/core';
import { ThemeChoice, ThemeService } from '../theme/theme.service';

/** When the light variant shows: the media query of its `source`. */
const DARK_MEDIA: Record<ThemeChoice, string> = { system: '(prefers-color-scheme: dark)', dark: 'all', light: 'not all' };

/** The wordmark is black, so dark mode gets the light variant. The host is a `picture` so what holds it can size the `img` directly. */
@Component({
  selector: 'picture[fgLogo]',
  standalone: true,
  template: `
    <source srcset="Logo_horizontal_dark.png" [media]="darkMedia()" />
    <img src="Logo_horizontal.png" [alt]="alt()" width="1762" height="592" />
  `,
})
export class Logo {
  readonly alt = input('FerrisGit');
  private readonly themes = inject(ThemeService);
  protected readonly darkMedia = computed(() => DARK_MEDIA[this.themes.choice()]);
}
