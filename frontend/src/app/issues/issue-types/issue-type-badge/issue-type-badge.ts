import { Component, computed, input } from '@angular/core';
import { Badge } from '@masmarino/gabarit/badge';
import { issueTypePresentation } from '../../issue-kind';
import type { IssueType, IssueTypeRef } from '../issue-types.service';

/** The name of a type, behind its icon in its colour. */
@Component({
  selector: 'fg-issue-type-badge',
  standalone: true,
  imports: [Badge],
  template: `<gbt-badge variant="neutral" [icon]="shown().icon" [title]="shown().label" [style.--issue-type-color]="shown().color">{{ shown().label }}</gbt-badge>`,
  styles: `
    :host {
      display: inline-flex;
      min-width: 0;
      max-width: 100%;
    }

    gbt-badge,
    gbt-badge ::ng-deep .gbt-badge {
      min-width: 0;
      max-width: 100%;
    }

    /* A name has up to 60 characters. */
    gbt-badge ::ng-deep .gbt-badge > span {
      overflow: hidden;
      text-overflow: ellipsis;
    }

    /* Mixed with the text: any colour stays readable on both themes. */
    gbt-badge ::ng-deep .gbt-badge__icon {
      color: color-mix(in srgb, var(--issue-type-color) 75%, var(--text-primary));
    }
  `,
})
export class IssueTypeBadge {
  type = input.required<IssueType | IssueTypeRef>();
  protected shown = computed(() => issueTypePresentation(this.type()));
}
