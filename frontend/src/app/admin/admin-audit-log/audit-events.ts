import { ListRowTone } from '@masmarino/gabarit/list-row';
import { t } from '../../shared/i18n/translator';

export interface AuditEventPresentation {
  label: string;
  icon: string;
  tone: ListRowTone;
}

/** Every type the server records, in the order the filter lists them: sign-ins, Git, the account's own settings, administration. */
const EVENTS: Record<string, { icon: string; tone: ListRowTone }> = {
  LoginSucceeded: { icon: 'circle-check', tone: 'success' },
  LoginFailed: { icon: 'circle-x', tone: 'error' },
  MfaVerificationFailed: { icon: 'shield-alert', tone: 'error' },
  PasskeyVerificationFailed: { icon: 'shield-alert', tone: 'error' },
  DeviceLoginApproved: { icon: 'monitor', tone: 'info' },
  SessionsRevoked: { icon: 'log-out', tone: 'neutral' },
  GitAccessDenied: { icon: 'lock', tone: 'warning' },
  GitTokenInvalid: { icon: 'key', tone: 'warning' },
  MfaEnrolled: { icon: 'shield-check', tone: 'success' },
  MfaDisabled: { icon: 'shield-off', tone: 'warning' },
  PasskeyAdded: { icon: 'key', tone: 'success' },
  PasskeyDeleted: { icon: 'key', tone: 'warning' },
  EmailChanged: { icon: 'mail', tone: 'warning' },
  GitTokenCreated: { icon: 'key', tone: 'neutral' },
  GitTokenRevoked: { icon: 'key', tone: 'neutral' },
  AccessTokenCreated: { icon: 'terminal', tone: 'neutral' },
  AccessTokenRevoked: { icon: 'terminal', tone: 'neutral' },
  RunnerRegistered: { icon: 'server', tone: 'neutral' },
  MfaResetByAdmin: { icon: 'refresh-cw', tone: 'info' },
  PasswordResetByAdmin: { icon: 'refresh-cw', tone: 'info' },
  AdminGranted: { icon: 'shield-plus', tone: 'info' },
  AdminRevoked: { icon: 'shield-off', tone: 'info' },
  UserDeletedByAdmin: { icon: 'trash-2', tone: 'warning' },
};

export const AUDIT_EVENT_TYPES = Object.keys(EVENTS);

export const isAuditEventType = (type: string): boolean => Object.hasOwn(EVENTS, type);

/** A type this page doesn't know yet shows under the server's name for it. */
export function auditEventPresentation(type: string): AuditEventPresentation {
  return isAuditEventType(type) ? { ...EVENTS[type], label: t(`admin.audit.type.${type}`) } : { icon: 'activity', tone: 'neutral', label: type };
}
