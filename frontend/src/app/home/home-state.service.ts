import { computed, inject, Injectable, signal } from '@angular/core';
import { DashboardProject, DashboardResponse, DashboardService } from './dashboard.service';
import { todos } from './todo';

/** What awaits the reader, shared by the home page and the count beside it in the navigation. */
@Injectable({ providedIn: 'root' })
export class HomeState {
  private dashboard = inject(DashboardService);
  private pending = false;

  /** `null` until the first answer. Kept while a new one is on its way, so coming back to the page shows it at once. */
  readonly data = signal<DashboardResponse | null>(null);
  readonly failed = signal(false);
  readonly projects = signal<DashboardProject[]>([]);

  readonly todos = computed(() => {
    const data = this.data();
    return data ? todos(data) : [];
  });

  load(): void {
    if (this.pending) {
      return;
    }
    this.pending = true;
    this.failed.set(false);
    this.dashboard.get().subscribe({
      next: (data) => {
        this.pending = false;
        this.data.set(data);
      },
      error: () => {
        this.pending = false;
        this.failed.set(true);
      },
    });
  }

  loadProjects(): void {
    // The page stands without them.
    this.dashboard.projects().subscribe({ next: (projects) => this.projects.set(projects), error: () => {} });
  }

  /** After signing out, or the next account would see this one's work. */
  clear(): void {
    this.data.set(null);
    this.projects.set([]);
  }
}
