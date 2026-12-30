import { HttpClient, HttpParams } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';
import { RepositoryVisibility } from './repository-visibility';

export type RepositoryRole = 'owner' | 'reader' | 'contributor' | 'maintainer';

/** Roles that can be granted; the owner never is. */
export type MemberRole = Exclude<RepositoryRole, 'owner'>;

export interface Repository {
  id: string;
  name: string;
  description: string;
  owner: string;
  role: RepositoryRole;
  visibility: RepositoryVisibility;
  createdAt: string;
  /** `[ownerUsername, name]` or `[...ancestorGroupNames, name]`. Build links from this: `owner` is just the creator. */
  path: string[];
  starCount?: number;
  isStarred?: boolean;
  sizeBytes?: number;
}

/** A personal repository is only transferred or deleted by the person it belongs to; one in a group, by its Maintainers. */
export function isSomeoneElses(repository: Repository): boolean {
  return repository.path.length === 2 && repository.path[0] === repository.owner && repository.role !== 'owner';
}

export interface CreateRepositoryOptions {
  description?: string;
  ciEnabled?: boolean;
  requiredApprovals?: number;
  pipelineFilePath?: string;
  groupPath?: string;
}

export interface TreeEntry {
  name: string;
  isDir: boolean;
  lastCommit: CommitInfo | null;
}

export interface BlobContent {
  sha: string;
  size: number;
  isBinary: boolean;
  content: string | null;
}

export interface ReadmeContent {
  content: string | null;
}

export interface StarResponse {
  starCount: number;
  isStarred: boolean;
}

export interface Contributor {
  name: string;
  email: string;
  commitCount: number;
}

export interface LanguageStat {
  name: string;
  bytes: number;
  percentage: number;
}

export interface CommitInfo {
  sha: string;
  message: string;
  authorName: string;
  authorEmail: string;
  committedAt: string;
}

/** `path` is where a repository lives now; it differs from the one asked for when that was an old, redirected path. */
export type ResolvedPath =
  | { type: 'personalRepository'; repositoryId: string; path?: string[] }
  | { type: 'group'; groupId: string; chain: { id: string; name: string }[]; role: MemberRole | null }
  | { type: 'groupRepository'; repositoryId: string; chain: { id: string; name: string }[]; path?: string[] };

export interface GraphCommit extends CommitInfo {
  tags: string[];
}

export interface BranchLane {
  /** `null` for a branch deleted once merged. */
  name: string | null;
  /** Newest first. */
  commits: CommitInfo[];
  forkSha: string | null;
  mergeSha: string | null;
}

/** The recent history of the default branch, with the branches merged into it and those still open. */
export interface BranchGraph {
  defaultBranch: string;
  commits: GraphCommit[];
  branches: BranchLane[];
  openBranchCount: number;
}

@Injectable({ providedIn: 'root' })
export class RepositoriesService {
  private http = inject(HttpClient);

  list(options: { starred?: boolean } = {}) {
    const params: Record<string, string> = options.starred ? { starred: 'true' } : {};
    return this.http.get<Repository[]>('/api/repositories', { params });
  }

  create(name: string, visibility: RepositoryVisibility, options: CreateRepositoryOptions = {}) {
    return this.http.post<Repository>('/api/repositories', { name, visibility, ...options });
  }

  getById(repositoryId: string) {
    return this.http.get<Repository>(`/api/repositories/by-id/${repositoryId}`);
  }

  /** Only the fields present change. Name and owner are fixed because they are in the clone URL. */
  /** A new `name` or `namespace` (a username or a group path) moves the repository; its old path redirects. */
  update(repositoryId: string, update: { description?: string; visibility?: RepositoryVisibility; name?: string; namespace?: string }) {
    return this.http.patch<Repository>(`/api/repositories/by-id/${repositoryId}`, update);
  }

  delete(repositoryId: string) {
    return this.http.delete<void>(`/api/repositories/by-id/${repositoryId}`);
  }

  /** `lastCommit: false` skips the server's expensive per-entry last-commit lookup; entries then have a null `lastCommit`. */
  treeAt(repositoryId: string, ref: string, path: string[], options?: { lastCommit?: boolean }) {
    const suffix = path.length > 0 ? `/${path.map(encodeURIComponent).join('/')}` : '';
    const params = options?.lastCommit === false ? new HttpParams().set('lastCommit', 'false') : undefined;
    return this.http.get<TreeEntry[]>(`/api/repositories/by-id/${repositoryId}/tree/${encodeURIComponent(ref)}${suffix}`, { params });
  }

  blobAt(repositoryId: string, ref: string, path: string[]) {
    return this.http.get<BlobContent>(`/api/repositories/by-id/${repositoryId}/blob/${encodeURIComponent(ref)}/${path.map(encodeURIComponent).join('/')}`);
  }

  readmeAt(repositoryId: string, ref: string) {
    return this.http.get<ReadmeContent>(`/api/repositories/by-id/${repositoryId}/readme/${encodeURIComponent(ref)}`);
  }

  star(repositoryId: string) {
    return this.http.post<StarResponse>(`/api/repositories/by-id/${repositoryId}/star`, {});
  }

  unstar(repositoryId: string) {
    return this.http.delete<StarResponse>(`/api/repositories/by-id/${repositoryId}/star`);
  }

  listContributors(repositoryId: string, ref: string) {
    return this.http.get<Contributor[]>(`/api/repositories/by-id/${repositoryId}/contributors/${encodeURIComponent(ref)}`);
  }

  getLanguages(repositoryId: string, ref: string) {
    return this.http.get<{ languages: LanguageStat[] }>(`/api/repositories/by-id/${repositoryId}/languages/${encodeURIComponent(ref)}`);
  }

  branchGraph(repositoryId: string) {
    return this.http.get<BranchGraph | null>(`/api/repositories/by-id/${repositoryId}/graph`);
  }

  commitsById(repositoryId: string, ref?: string) {
    const params = ref ? new HttpParams().set('ref', ref) : undefined;
    return this.http.get<CommitInfo[]>(`/api/repositories/by-id/${repositoryId}/commits`, { params });
  }

  listForGroup(groupId: string) {
    return this.http.get<Repository[]>(`/api/groups/${groupId}/repositories`);
  }

  resolve(segments: string[]) {
    return this.http.get<ResolvedPath>(`/api/resolve/${segments.map(encodeURIComponent).join('/')}`);
  }

  cloneUrl(path: string[]): string {
    return `${location.origin}/${path.join('/')}.git`;
  }
}
