import { Component, model } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { t } from '../i18n/translator';

export const PALETTE: { color: string; name: string }[] = [
  {
    color: '#dc2626',
    get name() {
      return t('repositories.colors.red');
    },
  },
  {
    color: '#ea580c',
    get name() {
      return t('repositories.colors.orange');
    },
  },
  {
    color: '#ca8a04',
    get name() {
      return t('repositories.colors.yellow');
    },
  },
  {
    color: '#16a34a',
    get name() {
      return t('repositories.colors.green');
    },
  },
  {
    color: '#0d9488',
    get name() {
      return t('repositories.colors.teal');
    },
  },
  {
    color: '#2563eb',
    get name() {
      return t('repositories.colors.blue');
    },
  },
  {
    color: '#4f46e5',
    get name() {
      return t('repositories.colors.indigo');
    },
  },
  {
    color: '#7c3aed',
    get name() {
      return t('repositories.colors.violet');
    },
  },
  {
    color: '#c026d3',
    get name() {
      return t('repositories.colors.fuchsia');
    },
  },
  {
    color: '#db2777',
    get name() {
      return t('repositories.colors.pink');
    },
  },
  {
    color: '#57534e',
    get name() {
      return t('repositories.colors.brown');
    },
  },
  {
    color: '#6b7280',
    get name() {
      return t('repositories.colors.grey');
    },
  },
];

let nextId = 0;

/** Picks one of the colours of the labels and of the issue types. Another one, set through the API, checks none. */
@Component({
  selector: 'fg-color-palette',
  standalone: true,
  imports: [TranslocoPipe],
  templateUrl: './color-palette.html',
  styleUrl: './color-palette.scss',
})
export class ColorPalette {
  color = model.required<string>();

  protected readonly palette = PALETTE;
  protected readonly name = `color-palette-${nextId++}`;
}
