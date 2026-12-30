import { Component, inject } from '@angular/core';
import { Router, RouterOutlet } from '@angular/router';
import { AuthService } from './auth/auth.service';
import { loginUrl } from './auth/login-link';
import { PasswordPrompt } from './auth/password-prompt/password-prompt';
import { LocaleScope } from './shared/i18n/locale-scope';
import { activeLanguage } from './shared/i18n/translator';

@Component({
  selector: 'fg-root',
  standalone: true,
  imports: [RouterOutlet, LocaleScope, PasswordPrompt],
  templateUrl: './app.html',
  styleUrl: './app.scss',
  host: { '(window:storage)': 'followSignOut()' },
})
export class App {
  private readonly auth = inject(AuthService);
  private readonly router = inject(Router);
  protected readonly language = activeLanguage;

  /** Signing out in a tab signs the others out: whoever comes next to this computer must not find one still open. */
  protected followSignOut(): void {
    if (this.auth.signedOutElsewhere()) {
      this.auth.logout();
      this.router.navigateByUrl(loginUrl(this.router.url));
    }
  }
}
