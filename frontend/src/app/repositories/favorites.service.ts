import { inject, Injectable, signal } from '@angular/core';
import { RepositoriesService, Repository } from './repositories.service';

/** The repositories the reader starred, for the navigation. */
@Injectable({ providedIn: 'root' })
export class FavoritesService {
  private repositories = inject(RepositoriesService);
  readonly favorites = signal<Repository[]>([]);

  load(): void {
    // The navigation stands without them.
    this.repositories.list({ starred: true }).subscribe({ next: (favorites) => this.favorites.set(favorites), error: () => {} });
  }

  /** Follows a star the reader just gave or took back. */
  follow(repository: Repository, isStarred: boolean): void {
    this.favorites.update((favorites) => {
      const others = favorites.filter((favorite) => favorite.id !== repository.id);
      return isStarred ? [...others, repository] : others;
    });
  }
}
