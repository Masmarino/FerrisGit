import { Component, input, signal } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';

/** The filters of a list, beside it. On a phone they would come after the whole list: they stand above it instead, folded. */
@Component({
  selector: 'fg-list-filters',
  standalone: true,
  imports: [TranslocoPipe, Button],
  template: `
    <gbt-button class="list-filters__toggle" variant="secondary" iconName="sliders-horizontal" [text]="'common.sortAndFilter' | transloco" [attr.data-open]="open()" (clicked)="open.set(!open())" />
    <div class="list-filters__fields" [class.list-filters__fields--open]="open() || active()"><ng-content /></div>
  `,
  styleUrl: './list-filters.scss',
})
export class ListFilters {
  /** A filter is set: it stays in sight. */
  active = input(false);
  protected readonly open = signal(false);
}
