import { afterNextRender, inject, Injector, Signal, signal } from '@angular/core';
import { Router } from '@angular/router';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { AdminUser, AdminUsersService } from '../admin-users.service';
import { AuthService } from '../../auth/auth.service';
import { MeService } from '../../shell/me.service';
import { t } from '../../shared/i18n/translator';
import {
  alreadyActive,
  apiMessage,
  demoteFailed,
  demotedToast,
  invitationResentToast,
  lastAdminDemoteRefused,
  mfaResetDone,
  mfaResetFailed,
  notActivated,
  OWN_PASSWORD_REFUSED,
  passwordResetFailed,
  passwordResetToast,
  PENDING_ACTIVATION_REFUSED,
  promoteFailed,
  promotedToast,
  resendFailed,
  selfDemotedToast,
} from './admin-user-presentation';
import { LinkMailFailed, MailFailure } from './link-mail-failed/link-mail-failed';

type ApiError = { status?: number; error?: unknown };

/** What is asked before it is done. */
export type AskedKind = 'mfa' | 'password' | 'demote';

export interface AskedAction {
  kind: AskedKind;
  user: AdminUser;
}

/** What the page showing the accounts does around an action. */
export interface AccountPage {
  /** The alert about a link that could not be sent, once shown. */
  mailAlert: Signal<LinkMailFailed | undefined>;
  patch(id: string, patch: Partial<AdminUser>): void;
  /** Reads the accounts again: one of them isn't what the page thought. */
  reload(): void;
  /** Puts focus back on the account's actions: the menu closed or became the spinner, and took the focus with it. */
  focusActions(id: string): void;
  /**
   * The account no longer exists. False when the page has nothing special to do: the action then reports a failure like
   * any other.
   */
  gone(action: AskedKind | 'resend' | 'promote', id: string): boolean;
}

/**
 * What an administrator does to an account, from the list or from the account's page: sending the invitation again,
 * resetting the two-factor or the password, giving and removing the administrator rights. Created in an injection context.
 */
export class AccountActions {
  private users = inject(AdminUsersService);
  private toast = inject(GbtToastService);
  private auth = inject(AuthService);
  private router = inject(Router);
  private me = inject(MeService);
  private injector = inject(Injector);

  /** What each account is busy with, by id. */
  readonly busy = signal<ReadonlyMap<string, string>>(new Map());
  /** The action waiting for a confirmation. */
  readonly asked = signal<AskedAction | null>(null);
  /** The confirmed action is on its way. */
  readonly working = signal(false);
  readonly mailFailure = signal<MailFailure | null>(null);

  constructor(private page: AccountPage) {}

  resend(user: AdminUser): void {
    if (this.busy().has(user.id)) {
      return;
    }
    this.setBusy(user.id, t('common.sending'));
    this.users.resend(user.id).subscribe({
      next: (result) => {
        this.setBusy(user.id, null);
        this.page.patch(result.user.id, result.user);
        this.linkSent(user.id, result.emailSent ? invitationResentToast(result.user.email) : { kind: 'invitation', username: result.user.username, url: result.activationUrl, emailError: result.emailError });
      },
      error: (err: ApiError) => {
        this.setBusy(user.id, null);
        if (err.status === 404 && this.page.gone('resend', user.id)) {
          return;
        }
        this.page.focusActions(user.id);
        if (err.status === 400) {
          this.toast.show(alreadyActive(), 'error');
          this.page.reload();
        } else {
          this.toast.show(resendFailed(), 'error');
        }
      },
    });
  }

  ask(kind: AskedKind, user: AdminUser): void {
    this.asked.set({ kind, user });
  }

  /** The administrator's own account. */
  isSelf(user: AdminUser): boolean {
    return user.id === this.me.id();
  }

  cancel(): void {
    const asked = this.asked();
    if (asked && !this.working()) {
      this.asked.set(null);
      this.page.focusActions(asked.user.id);
    }
  }

  confirm(): void {
    const asked = this.asked();
    if (!asked || this.working()) {
      return;
    }
    this.working.set(true);
    switch (asked.kind) {
      case 'mfa':
        return this.resetMfa(asked);
      case 'password':
        return this.resetPassword(asked);
      case 'demote':
        return this.demote(asked);
    }
  }

  /** Giving the rights is done at once, removing them is asked first. */
  toggleAdmin(user: AdminUser): void {
    if (user.isAdmin) {
      this.ask('demote', user);
    } else {
      this.promote(user);
    }
  }

  dismissMailFailure(): void {
    this.mailFailure.set(null);
  }

  private resetMfa({ user }: AskedAction): void {
    const self = this.isSelf(user);
    this.users.resetMfa(user.id).subscribe({
      next: () => {
        this.done();
        if (self) {
          // The server ended every session of this account, this one included.
          this.auth.logout();
          void this.router.navigateByUrl('/login');
          return;
        }
        this.page.patch(user.id, { mfaEnabled: false });
        this.toast.show(mfaResetDone());
        this.page.focusActions(user.id);
      },
      error: (err: ApiError) => {
        this.done();
        if (err.status === 404 && this.page.gone('mfa', user.id)) {
          return;
        }
        this.toast.show(mfaResetFailed(), 'error');
        this.page.focusActions(user.id);
      },
    });
  }

  private resetPassword({ user }: AskedAction): void {
    this.users.resetPassword(user.id).subscribe({
      next: (result) => {
        this.done();
        // When the e-mail fails, the old password no longer works: this link is the user's only way back in.
        this.linkSent(user.id, result.emailSent ? passwordResetToast(user.email) : { kind: 'password-reset', username: user.username, url: result.resetUrl, emailError: result.emailError });
      },
      error: (err: ApiError) => {
        this.done();
        if (err.status === 404 && this.page.gone('password', user.id)) {
          return;
        }
        this.page.focusActions(user.id);
        const refusal = err.status === 400 ? apiMessage(err) : null;
        if (refusal === OWN_PASSWORD_REFUSED) {
          this.toast.show(t('admin.users.ownPassword'), 'error');
        } else if (refusal === PENDING_ACTIVATION_REFUSED) {
          this.toast.show(notActivated(), 'error');
          this.page.reload();
        } else {
          this.toast.show(passwordResetFailed(), 'error');
        }
      },
    });
  }

  private promote(user: AdminUser): void {
    if (this.busy().has(user.id)) {
      return;
    }
    this.setBusy(user.id, t('common.saving'));
    this.users.setAdmin(user.id, true).subscribe({
      next: () => {
        this.setBusy(user.id, null);
        this.page.patch(user.id, { isAdmin: true });
        this.toast.show(promotedToast(user.username));
        this.page.focusActions(user.id);
      },
      error: (err: ApiError) => {
        this.setBusy(user.id, null);
        this.adminChangeFailed(user, err, 'promote', promoteFailed());
      },
    });
  }

  private demote({ user }: AskedAction): void {
    const self = this.isSelf(user);
    this.users.setAdmin(user.id, false).subscribe({
      next: () => {
        this.done();
        if (self) {
          // Drop the shell's admin section now instead of waiting for the `/auth/me` refresh.
          this.me.isAdmin.set(false);
          this.me.load();
          this.toast.show(selfDemotedToast());
          void this.router.navigateByUrl('/home');
          return;
        }
        this.page.patch(user.id, { isAdmin: false });
        this.toast.show(demotedToast(user.username));
        this.page.focusActions(user.id);
      },
      error: (err: ApiError) => {
        this.done();
        this.adminChangeFailed(user, err, 'demote', demoteFailed());
      },
    });
  }

  private adminChangeFailed(user: AdminUser, err: ApiError, action: 'promote' | 'demote', fallback: string): void {
    if (err.status === 404 && this.page.gone(action, user.id)) {
      return;
    }
    this.page.focusActions(user.id);
    this.toast.show(err.status === 409 ? lastAdminDemoteRefused() : fallback, 'error');
  }

  private done(): void {
    this.working.set(false);
    this.asked.set(null);
  }

  /** The e-mail left, which `outcome` says, or it didn't and the administrator has to pass the link on. */
  private linkSent(id: string, outcome: string | MailFailure): void {
    if (typeof outcome === 'string') {
      this.mailFailure.set(null);
      this.toast.show(outcome);
      this.page.focusActions(id);
      return;
    }
    this.mailFailure.set(outcome);
    // The alert sits above the content, maybe far from the actions, so it takes focus and gets read out.
    afterNextRender(() => this.page.mailAlert()?.focus(), { injector: this.injector });
  }

  private setBusy(id: string, label: string | null): void {
    this.busy.update((busy) => {
      const next = new Map(busy);
      if (label) {
        next.set(id, label);
      } else {
        next.delete(id);
      }
      return next;
    });
  }
}
