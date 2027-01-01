import { Component, computed, input } from '@angular/core';
import { Tag } from '@masmarino/gabarit/tag';
import { splitLabel } from '../label-scope';

/** A label, its scope apart from its value. */
@Component({
  selector: 'fg-label-tag',
  standalone: true,
  imports: [Tag],
  template: `
    @if (parts(); as label) {
      <gbt-tag class="label-tag__scope" [color]="color()">{{ label.scope }}</gbt-tag>
      <span class="sr-only">/</span>
      <span class="label-tag__value">{{ label.value }}</span>
    } @else {
      <gbt-tag [color]="color()">{{ name() }}</gbt-tag>
    }
  `,
  styleUrl: './label-tag.scss',
  host: { '[title]': 'name()', '[style.--label-color]': 'color()' },
})
export class LabelTag {
  name = input.required<string>();
  color = input.required<string>();
  protected parts = computed(() => splitLabel(this.name()));
}
