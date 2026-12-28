import { Component, computed, inject } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { NavigationEnd, Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { Icon } from '@masmarino/gabarit/icon';
import { filter, map } from 'rxjs';
import { HomeState } from '../../home/home-state.service';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { t } from '../../shared/i18n/translator';

type Place = 'home' | 'repositories' | 'merge-requests' | 'pipelines';

interface PhoneNavItem {
  place: Place;
  icon: string;
  text: string;
  link: string[];
}

function placeOf(url: string): Place | null {
  const path = url.split(/[?#]/)[0];
  const section = /\/-\/(merge-requests|pipelines)(\/|$)/.exec(path)?.[1];
  if (section) {
    return section as Place;
  }
  if (path === '/' || path.startsWith('/home')) {
    return 'home';
  }
  return path.startsWith('/repositories') ? 'repositories' : null;
}

/** The four main places within reach of the thumb on a phone; the menu keeps the others. */
@Component({
  selector: 'fg-phone-nav',
  standalone: true,
  imports: [TranslocoPipe, RouterLink, Icon],
  template: `
    <nav class="phone-nav" [attr.aria-label]="'shell.phoneNav' | transloco">
      @for (item of items(); track item.place) {
        <a class="phone-nav__item" [routerLink]="item.link" [attr.aria-current]="item.place === place() ? 'page' : null">
          <gbt-icon class="phone-nav__icon" [name]="item.icon" />
          <span class="phone-nav__text">{{ item.text }}</span>
        </a>
      }
    </nav>
  `,
  styleUrl: './phone-nav.scss',
})
export class PhoneNav {
  private router = inject(Router);
  private home = inject(HomeState);
  private repoContext = inject(RepositoryContextService);

  private url = toSignal(
    this.router.events.pipe(
      filter((event) => event instanceof NavigationEnd),
      map((event) => event.urlAfterRedirects),
    ),
    { initialValue: this.router.url },
  );
  protected place = computed(() => placeOf(this.url()));

  /** The repository whose merge requests and pipelines are one tap away: this one, the last one, else the reader's first. */
  private repository = computed(() => this.repoContext.lastPath() ?? this.home.projects()[0]?.repository.path ?? null);

  protected items = computed<PhoneNavItem[]>(() => {
    const path = this.repository();
    const current = this.repoContext.current()?.path;
    const list = ['/repositories'];
    const inside = (section: string) => (path ? [...list, ...path, '-', section] : list);
    // From a page of a repository, back to its overview; from there, to the others.
    const repositories = current && this.url().includes('/-/') ? [...list, ...current] : list;
    return [
      { place: 'home', icon: 'home', text: t('home.todo'), link: ['/home'] },
      { place: 'repositories', icon: 'code', text: t('nav.repositories'), link: repositories },
      { place: 'merge-requests', icon: 'git-pull-request', text: t('nav.short.mergeRequests'), link: inside('merge-requests') },
      { place: 'pipelines', icon: 'play', text: t('nav.pipelines'), link: inside('pipelines') },
    ];
  });
}
