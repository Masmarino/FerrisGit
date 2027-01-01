import { HttpClient } from '@angular/common/http';
import { inject, Injectable } from '@angular/core';

/** An issue's parent is exactly one level above it. */
export type IssueLevel = 'epic' | 'standard' | 'subtask';

/** From the top down. */
export const ISSUE_LEVELS: readonly IssueLevel[] = ['epic', 'standard', 'subtask'];

export const parentLevelOf = (level: IssueLevel): IssueLevel | null => ISSUE_LEVELS[ISSUE_LEVELS.indexOf(level) - 1] ?? null;
export const childLevelOf = (level: IssueLevel): IssueLevel | null => ISSUE_LEVELS[ISSUE_LEVELS.indexOf(level) + 1] ?? null;

/** What an issue says of its type. */
export interface IssueTypeRef {
  key: string;
  name: string;
  icon: string;
  color: string;
  level: IssueLevel;
  /** As FerrisGit ships it: its name is translated. */
  builtIn: boolean;
}

export type IssueFieldKind = 'text' | 'number' | 'date' | 'select' | 'checkbox' | 'url';
export type IssueFieldValue = string | number | boolean;
/** By field key. An empty field is left out. */
export type IssueFieldValues = Record<string, IssueFieldValue>;

export interface IssueField {
  /** Empty on a field that is not saved yet. */
  key: string;
  name: string;
  kind: IssueFieldKind;
  required: boolean;
  options: string[];
}

export interface IssueTypeDefinition {
  name: string;
  description: string;
  icon: string;
  color: string;
  level: IssueLevel;
  template: string;
  fields: IssueField[];
}

export interface IssueType extends IssueTypeDefinition {
  key: string;
  enabled: boolean;
  isDefault: boolean;
  origin: 'builtIn' | 'group' | 'repository';
  groupId: string | null;
  /** Defined by the repository or the group it was asked for, not inherited. */
  own: boolean;
  /** It replaces an inherited type: deleting it brings that one back. */
  redefines: boolean;
  issueCount: number;
}

export interface IssueTypeScheme {
  order: string[];
  disabled: string[];
  defaultKey: string | null;
}

export interface IssueTypeOwner {
  kind: 'repository' | 'group';
  id: string;
}

/** Every change answers with the whole list. */
@Injectable({ providedIn: 'root' })
export class IssueTypesService {
  private http = inject(HttpClient);

  private url(owner: IssueTypeOwner, rest: string): string {
    return `/api/${owner.kind === 'group' ? 'groups' : 'repositories'}/${owner.id}/${rest}`;
  }

  list(owner: IssueTypeOwner) {
    return this.http.get<IssueType[]>(this.url(owner, 'issue-types'));
  }

  create(owner: IssueTypeOwner, definition: IssueTypeDefinition) {
    return this.http.post<IssueType[]>(this.url(owner, 'issue-types'), definition);
  }

  update(owner: IssueTypeOwner, key: string, definition: IssueTypeDefinition) {
    return this.http.put<IssueType[]>(this.url(owner, `issue-types/${encodeURIComponent(key)}`), definition);
  }

  delete(owner: IssueTypeOwner, key: string, replacement: string | null) {
    return this.http.delete<IssueType[]>(this.url(owner, `issue-types/${encodeURIComponent(key)}`), { params: replacement ? { replacement } : {} });
  }

  setScheme(owner: IssueTypeOwner, scheme: IssueTypeScheme) {
    return this.http.put<IssueType[]>(this.url(owner, 'issue-type-scheme'), scheme);
  }

  resetScheme(owner: IssueTypeOwner) {
    return this.http.delete<IssueType[]>(this.url(owner, 'issue-type-scheme'));
  }
}
