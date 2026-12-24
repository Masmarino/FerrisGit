import { HttpClient, HttpParams } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';

export const AUDIT_PAGE_SIZE = 50;

/** Longer search texts get cut: the server refuses them. */
export const AUDIT_MAX_QUERY_LENGTH = 100;

export interface AuditUser {
  id: string;
  /** Null for an invitee who has not chosen one yet, and for a deleted account whose name is not known any more. */
  username: string | null;
  deleted: boolean;
}

export interface AuditEvent {
  id: number;
  occurredAt: string;
  /** One of `AUDIT_EVENT_TYPES`, or a name this version of the page doesn't know. */
  type: string;
  /** Who acted. Null when nobody was identified, as in a failed sign-in. */
  actor: AuditUser | null;
  /** The account the event is about, often the actor's own. */
  user: AuditUser | null;
  /** The name given with a refused sign-in or Git access: anyone can type anything there. */
  typedUsername: string | null;
  repositories: string[];
  tokenId: string | null;
}

export interface AuditLogPage {
  items: AuditEvent[];
  total: number;
  page: number;
  perPage: number;
}

export interface AuditFilter {
  q: string;
  types: string[];
  /** Local days, both included. */
  from: Date | null;
  to: Date | null;
}

const BASE = '/api/admin/audit-log';

function filterParams(filter: AuditFilter): HttpParams {
  let params = new HttpParams();
  if (filter.q) {
    params = params.set('q', filter.q);
  }
  if (filter.types.length > 0) {
    params = params.set('type', filter.types.join(','));
  }
  if (filter.from) {
    params = params.set('from', filter.from.toISOString());
  }
  if (filter.to) {
    // The server leaves the end out, so it gets the next day's midnight. Not 24 hours later: some days have 23 or 25.
    params = params.set('to', new Date(filter.to.getFullYear(), filter.to.getMonth(), filter.to.getDate() + 1).toISOString());
  }
  return params;
}

@Injectable({ providedIn: 'root' })
export class AdminAuditService {
  private http = inject(HttpClient);

  /** `page` is 1-based. */
  list(filter: AuditFilter, page: number) {
    return this.http.get<AuditLogPage>(BASE, { params: filterParams(filter).set('page', page).set('perPage', AUDIT_PAGE_SIZE) });
  }

  /** Every event that matches, as CSV. */
  export(filter: AuditFilter) {
    return this.http.get(`${BASE}/export`, { params: filterParams(filter), responseType: 'blob' });
  }
}
