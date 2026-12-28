import { signal } from '@angular/core';

const KEY = 'ferrisgit.postponed';

const today = () => new Date().toDateString();

function read(): string[] {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? 'null') as { day: string; keys: string[] } | null;
    return saved?.day === today() && Array.isArray(saved.keys) ? saved.keys : [];
  } catch {
    return [];
  }
}

/** What the reader put off until the end of the day, kept in this browser. */
export function postponedTodos() {
  const keys = signal(read());
  return {
    keys: keys.asReadonly(),
    add(key: string): void {
      keys.update((current) => [...current.filter((other) => other !== key), key]);
      try {
        localStorage.setItem(KEY, JSON.stringify({ day: today(), keys: keys() }));
      } catch {
        // It still holds until the page is left.
      }
    },
  };
}
