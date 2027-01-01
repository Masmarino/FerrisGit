import { computed, inject, Provider } from '@angular/core';
import { REFERENCES_REPOSITORY } from '../shared/markdown-view/references';
import { RepositoryContextService } from './repository-context.service';

/** For a page of a repository: `#12` in its texts links to the repository's issues. */
export const provideReferences = (): Provider => ({
  provide: REFERENCES_REPOSITORY,
  useFactory: () => {
    const context = inject(RepositoryContextService);
    return computed(() => context.current()?.path ?? null);
  },
});
