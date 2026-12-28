import { ChangeDetectionStrategy, Component, computed, effect, inject, OnDestroy, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Title } from '@angular/platform-browser';
import { ActivatedRoute, Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { Button } from '@masmarino/gabarit/button';
import { GbtInput } from '@masmarino/gabarit/input';
import { Menu } from '@masmarino/gabarit/menu';
import { AuthService } from '../../auth/auth.service';
import { PageTitleService } from '../../shell/page-title.service';
import { RepositoryContextService } from '../../repositories/repository-context.service';
import { currentUrl } from '../../shared/current-url';
import { loginLink } from '../../auth/login-link';
import { LanguageSelect } from '../../shared/i18n/language-select/language-select';
import { Logo } from '../../shared/logo/logo';
import { THEME_ICONS, ThemeItems } from '../../shared/theme/theme-items/theme-items';
import { ThemeService } from '../../shared/theme/theme.service';
import { PUBLIC_CATALOG_MAX_QUERY_LENGTH as MAX_QUERY_LENGTH } from '../public-repositories.service';
import { TranslocoPipe } from '@jsverse/transloco';

const APP_NAME = 'FerrisGit';
const REPOSITORY_URL = 'https://github.com/Masmarino/FerrisGit';

/** The public pages' frame: a header (logo, quick search, docs, sign-in) above a centred column, no sidebar. */
@Component({
  selector: 'fg-public-layout',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, RouterLink, RouterLinkActive, RouterOutlet, Button, GbtInput, LanguageSelect, Logo, Menu, ThemeItems],
  templateUrl: './public-layout.html',
  styleUrl: './public-layout.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PublicLayout implements OnDestroy {
  private router = inject(Router);
  private url = currentUrl();
  /** Routes that fill the page, like the docs, say so in their data (`{ width: 'full' }`); the rest get a centred column. */
  protected readonly fullWidth = inject(ActivatedRoute).snapshot.data['width'] === 'full';
  private title = inject(Title);
  private pageTitle = inject(PageTitleService);
  private repoContext = inject(RepositoryContextService);
  protected isAuthenticated = inject(AuthService).isAuthenticated;

  protected readonly maxQueryLength = MAX_QUERY_LENGTH;
  protected readonly repositoryUrl = REPOSITORY_URL;
  protected query = signal('');

  private themes = inject(ThemeService);
  protected themeIcon = computed(() => THEME_ICONS[this.themes.choice()]);

  protected login = computed(() => loginLink(this.url()));

  constructor() {
    effect(() => {
      const page = this.pageTitle.title();
      const repository = this.repoContext.current()?.path.join('/');
      const parts = [page === APP_NAME ? '' : page, repository ?? '', APP_NAME].filter(Boolean);
      this.title.setTitle(parts.join(' · '));
    });
  }

  ngOnDestroy(): void {
    this.title.setTitle(APP_NAME);
  }

  protected search(): void {
    const q = this.query().trim().slice(0, MAX_QUERY_LENGTH);
    void this.router.navigate(['/explore'], { queryParams: { q: q || null } });
    this.query.set('');
  }
}
