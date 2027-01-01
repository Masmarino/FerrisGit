import { HttpClient } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';

export interface RunnerSummary {
  id: string;
  name: string;
  tags: string[];
  /** Whether it runs jobs in containers or directly on its machine. `null` until it first connects. */
  executor?: 'docker' | 'host' | null;
  lastHeartbeatAt: string | null;
  createdAt: string;
}

/** A runner on the instance's page, which lists those of every scope. */
export interface InstanceRunner extends RunnerSummary {
  /** `path` is the group's, the repository's or the user's name; `null` for the instance. */
  scope: { kind: 'instance' | 'group' | 'repository' | 'user'; path: string | null };
}

/** Whose runners are managed: the instance's, the signed-in user's, or those of a group or a repository. */
export type RunnerScope = { kind: 'instance' } | { kind: 'user' } | { kind: 'group' | 'repository'; id: string };

export interface ScopedRunners {
  registrationTokenConfigured: boolean;
  /** Only for a repository: it refuses the instance's runners. */
  ownRunnersOnly?: boolean;
  runners: RunnerSummary[];
}

export interface RegisteredRunner {
  id: string;
  name: string;
  tags: string[];
  token: string;
}

function baseUrl(scope: RunnerScope): string {
  switch (scope.kind) {
    case 'instance':
      return '/api/admin';
    case 'user':
      return '/api/me';
    case 'group':
      return `/api/groups/${scope.id}`;
    case 'repository':
      return `/api/repositories/${scope.id}`;
  }
}

@Injectable({ providedIn: 'root' })
export class RunnersService {
  private http = inject(HttpClient);

  /** Every runner of the instance, whatever its scope. For administrators. */
  list() {
    return this.http.get<InstanceRunner[]>('/api/admin/runners');
  }

  listIn(scope: RunnerScope) {
    return this.http.get<ScopedRunners>(`${baseUrl(scope)}/runners`);
  }

  register(scope: RunnerScope, name: string, tags: string[]) {
    return this.http.post<RegisteredRunner>(`${baseUrl(scope)}/runners`, { name, tags });
  }

  update(scope: RunnerScope, id: string, name: string, tags: string[]) {
    return this.http.patch<RunnerSummary>(`${baseUrl(scope)}/runners/${id}`, { name, tags });
  }

  revoke(scope: RunnerScope, id: string) {
    return this.http.delete<void>(`${baseUrl(scope)}/runners/${id}`);
  }

  newRegistrationToken(scope: RunnerScope) {
    return this.http.post<{ token: string }>(`${baseUrl(scope)}/runner-registration-token`, {});
  }

  removeRegistrationToken(scope: RunnerScope) {
    return this.http.delete<void>(`${baseUrl(scope)}/runner-registration-token`);
  }

  setOwnRunnersOnly(repositoryId: string, ownRunnersOnly: boolean) {
    return this.http.put<void>(`/api/repositories/${repositoryId}/runner-settings`, { ownRunnersOnly });
  }
}
