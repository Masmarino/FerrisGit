import { Component, inject } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Icon } from '@masmarino/gabarit/icon';
import { MenuItem } from '@masmarino/gabarit/menu';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { AuthService } from '../../../auth/auth.service';
import { MeService } from '../../../shell/me.service';
import { t } from '../../i18n/translator';
import { ThemeChoice, ThemeService } from '../theme.service';

export const THEME_ICONS: Record<ThemeChoice, string> = { system: 'monitor', light: 'sun', dark: 'moon' };

/**
 * The three themes as items of a `gbt-menu`. The choice applies at once and stays in this browser, and on the account
 * too when someone is signed in.
 */
@Component({
  selector: 'fg-theme-items',
  imports: [Icon, MenuItem, TranslocoPipe],
  host: { role: 'group', '[attr.aria-label]': 'label' },
  templateUrl: './theme-items.html',
  styleUrl: './theme-items.scss',
})
export class ThemeItems {
  protected readonly themes = inject(ThemeService);
  private readonly auth = inject(AuthService);
  private readonly me = inject(MeService);
  private readonly toast = inject(GbtToastService);

  // Read once: a change of language builds the views again.
  protected readonly label = t('theme.label');

  protected readonly options: { value: ThemeChoice; icon: string }[] = [
    { value: 'system', icon: THEME_ICONS.system },
    { value: 'light', icon: THEME_ICONS.light },
    { value: 'dark', icon: THEME_ICONS.dark },
  ];

  protected choose(choice: ThemeChoice): void {
    if (choice === this.themes.choice()) {
      return;
    }
    this.themes.choose(choice);
    if (this.auth.isAuthenticated()) {
      this.me.updateTheme(choice).subscribe({ error: () => this.toast.show(t('theme.saveFailed'), 'error') });
    }
  }
}
