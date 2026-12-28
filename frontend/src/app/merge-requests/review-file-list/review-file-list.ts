import { Component, computed, input, output } from '@angular/core';
import { Icon } from '@masmarino/gabarit/icon';
import { ProgressBar } from '@masmarino/gabarit/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';

export interface ReviewFile {
  path: string;
  directory: string;
  name: string;
  added: number;
  removed: number;
  openDiscussions: number;
  read: boolean;
}

/** The files of a merge request in the order to read them, with what is left to read. */
@Component({
  selector: 'fg-review-file-list',
  standalone: true,
  imports: [TranslocoPipe, Icon, ProgressBar],
  templateUrl: './review-file-list.html',
  styleUrl: './review-file-list.scss',
})
export class ReviewFileList {
  files = input.required<ReviewFile[]>();
  current = input<string | null>(null);

  picked = output<string>();

  protected readCount = computed(() => this.files().filter((file) => file.read).length);
}
