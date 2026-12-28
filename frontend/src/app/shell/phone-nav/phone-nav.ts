import { Component, computed, inject } from '@angular/core';
import { RouterLink, RouterLinkActive } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Icon } from '@masmarino/gabarit/icon';
import { HomeState } from '../../home/home-state.service';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { SettingsService, usesRunners } from '../../settings/settings.service';
import { t } from '../../shared/i18n/translator';
import { MeService } from '../me.service';

interface PhoneNavItem {
  icon: string;
  text: string;
  link: string[];
  exact?: boolean;
  count?: number;
}

/** The main places within reach of the thumb on a phone; the menu keeps the others. */
@Component({
  selector: 'fg-phone-nav',
  standalone: true,
  imports: [TranslocoPipe, RouterLink, RouterLinkActive, Icon],
  template: `
    <nav class="phone-nav" [attr.aria-label]="'shell.phoneNav' | transloco">
      @for (item of items(); track item.icon) {
        <a class="phone-nav__item" [routerLink]="item.link" routerLinkActive="phone-nav__item--active" ariaCurrentWhenActive="page" [routerLinkActiveOptions]="{ exact: item.exact ?? false }">
          <span class="phone-nav__icon">
            <gbt-icon [name]="item.icon" />
            @if (item.count) {
              <span class="phone-nav__count">{{ item.count }}</span>
            }
          </span>
          <span class="phone-nav__text">{{ item.text }}</span>
        </a>
      }
    </nav>
  `,
  styleUrl: './phone-nav.scss',
})
export class PhoneNav {
  private home = inject(HomeState);
  private me = inject(MeService);
  private repoContext = inject(RepositoryContextService);
  private settings = inject(SettingsService);

  protected readonly items = computed<PhoneNavItem[]>(() => {
    const home: PhoneNavItem = { icon: 'home', text: t('home.todo'), link: ['/home'], count: this.home.todos().length };
    const repository = this.repoContext.current();
    if (repository) {
      const root = ['/repositories', ...repository.path];
      return [
        home,
        { icon: 'folder-git-2', text: t('nav.overview'), link: root, exact: true },
        { icon: 'git-pull-request', text: t('nav.short.mergeRequests'), link: [...root, '-', 'merge-requests'] },
        { icon: 'circle-dot', text: t('nav.short.issues'), link: [...root, '-', 'issues'] },
        { icon: 'play', text: t('nav.pipelines'), link: [...root, '-', 'pipelines'] },
      ];
    }
    const items: PhoneNavItem[] = [home, { icon: 'folder-git-2', text: t('nav.repositories'), link: ['/repositories'] }];
    if (usesRunners(this.settings.publicSettings()?.executionEngine)) {
      items.push({ icon: 'server', text: t('nav.runners'), link: ['/runners'] });
    }
    if (this.me.isAdmin()) {
      items.push({ icon: 'settings', text: t('nav.short.administration'), link: ['/admin'] });
    }
    return items;
  });
}
