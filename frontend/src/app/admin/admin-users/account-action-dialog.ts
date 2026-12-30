import { Component, computed, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { ConfirmDangerModal } from '@masmarino/gabarit/confirm-danger-modal';
import { AccountActions, AskedAction, AskedKind } from './account-actions';
import { demoteMessage, mfaResetMessage, passwordResetMessage } from './admin-user-presentation';

interface Wording {
  /** Translation keys. */
  heading: string;
  confirm: string;
  busy: string;
  icon: string;
  message: (asked: AskedAction, self: boolean) => string;
}

const WORDINGS: Record<AskedKind, Wording> = {
  mfa: { heading: 'admin.users.resetMfa', confirm: 'common.reset', busy: 'common.resetting', icon: 'refresh-cw', message: ({ user }, self) => mfaResetMessage(user.username, self) },
  password: { heading: 'admin.users.resetPassword', confirm: 'common.reset', busy: 'common.resetting', icon: 'key', message: ({ user }) => passwordResetMessage(user.username) },
  demote: { heading: 'admin.users.demote', confirm: 'admin.users.removeRights', busy: 'admin.users.removing', icon: 'shield-off', message: ({ user }, self) => demoteMessage(user.username, self) },
};

/** Asks before an action of {@link AccountActions} that needs it. */
@Component({
  selector: 'fg-account-action-dialog',
  standalone: true,
  imports: [ConfirmDangerModal, TranslocoPipe],
  template: `
    @if (shown(); as shown) {
      <gbt-confirm-danger-modal
        [isOpen]="true"
        [heading]="shown.heading | transloco"
        [message]="shown.text"
        [confirmLabel]="shown.confirm | transloco"
        [confirmIcon]="shown.icon"
        [cancelLabel]="'common.cancel' | transloco"
        [closeLabel]="'common.close' | transloco"
        [busyLabel]="shown.busy | transloco"
        [busy]="actions().working()"
        (confirmed)="actions().confirm()"
        (closed)="actions().cancel()"
      />
    }
  `,
})
export class AccountActionDialog {
  actions = input.required<AccountActions>();

  protected shown = computed(() => {
    const asked = this.actions().asked();
    if (asked === null) {
      return null;
    }
    const wording = WORDINGS[asked.kind];
    return { ...wording, text: wording.message(asked, this.actions().isSelf(asked.user)) };
  });
}
