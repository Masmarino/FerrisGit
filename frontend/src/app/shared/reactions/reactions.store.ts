import { HttpClient } from '@angular/common/http';
import { Injectable, computed, inject, signal } from '@angular/core';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { t } from '../i18n/translator';
import { UserRef } from '../user-ref';

export interface Reaction {
  /** `null` on the description. */
  commentId: string | null;
  name: string;
  emoji: string;
  users: UserRef[];
}

/** The reactions of an issue or a merge request and of its comments. Provided by the page that shows it. */
@Injectable()
export class ReactionsStore {
  private http = inject(HttpClient);
  private toast = inject(GbtToastService);

  private url = signal<string | null>(null);
  private reactions = signal<Reaction[]>([]);
  /** Only the answer to the last click is shown: an older one would undo it on screen. */
  private asked = 0;

  readonly loaded = signal(false);
  private byComment = computed(() => {
    const groups = new Map<string | null, Reaction[]>();
    for (const reaction of this.reactions()) {
      groups.set(reaction.commentId, [...(groups.get(reaction.commentId) ?? []), reaction]);
    }
    return groups;
  });

  /** `url` is the one of the issue or the merge request. */
  load(url: string): void {
    this.url.set(url);
    this.http.get<Reaction[]>(`${url}/reactions`).subscribe({
      next: (reactions) => {
        this.reactions.set(reactions);
        this.loaded.set(true);
      },
      // Without them the page is still whole: nothing to say.
      error: () => this.loaded.set(false),
    });
  }

  of(commentId: string | null): Reaction[] {
    return this.byComment().get(commentId) ?? [];
  }

  set(commentId: string | null, name: string, on: boolean): void {
    const url = `${this.url()}${commentId ? `/comments/${commentId}` : ''}/reactions/${name}`;
    const asked = ++this.asked;
    (on ? this.http.put<Reaction[]>(url, null) : this.http.delete<Reaction[]>(url)).subscribe({
      next: (reactions) => {
        if (asked === this.asked) this.reactions.set(reactions);
      },
      error: () => this.toast.show(t('reactions.failed'), 'error'),
    });
  }
}
