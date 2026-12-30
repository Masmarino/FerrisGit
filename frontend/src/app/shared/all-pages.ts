import { EMPTY, expand, map, Observable, reduce } from 'rxjs';

/** How many entries the server puts in a page of a long list: one with fewer is the last. */
const PAGE_SIZE = 500;

/** A list the server gives by pages, whole. An entry that moved to the next page meanwhile is there once. */
export function allPages<T extends { id: string }>(load: (page: number) => Observable<T[]>): Observable<T[]> {
  return load(1).pipe(
    expand((page, index) => (page.length < PAGE_SIZE ? EMPTY : load(index + 2))),
    reduce((entries, page) => {
      page.forEach((entry) => entries.set(entry.id, entry));
      return entries;
    }, new Map<string, T>()),
    map((entries) => [...entries.values()]),
  );
}
