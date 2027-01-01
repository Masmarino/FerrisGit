import { booleanAttribute, Component, computed, input } from '@angular/core';
import { Badge } from '@masmarino/gabarit/badge';
import { Icon } from '@masmarino/gabarit/icon';
import { issueTypePresentation } from '../../issue-kind';
import type { IssueType, IssueTypeRef } from '../issue-types.service';

/** The name of a type, behind its icon in its colour. `plain` leaves the pill out, where labels are already pills. */
@Component({
  selector: 'fg-issue-type-badge',
  standalone: true,
  imports: [Badge, Icon],
  template: `
    @if (plain()) {
      <span class="plain" [title]="shown().label" [style.--issue-type-color]="shown().color"><gbt-icon [name]="shown().icon" aria-hidden="true" /><span>{{ shown().label }}</span></span>
    } @else {
      <gbt-badge variant="neutral" [icon]="shown().icon" [title]="shown().label" [style.--issue-type-color]="shown().color">{{ shown().label }}</gbt-badge>
    }
  `,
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

    .plain {
      display: inline-flex;
      align-items: center;
      gap: 0.3125rem;
      min-width: 0;
      max-width: 100%;
    }

    .plain gbt-icon {
      flex: none;
    }

    /* A name has up to 60 characters. */
    .plain > span {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    gbt-badge ::ng-deep .gbt-badge > span {
      overflow: hidden;
      text-overflow: ellipsis;
    }

    /* Mixed with the text: any colour stays readable on both themes. */
    .plain gbt-icon,
    gbt-badge ::ng-deep .gbt-badge__icon {
      color: color-mix(in srgb, var(--issue-type-color) 75%, var(--text-primary));
    }
  `,
})
export class IssueTypeBadge {
  type = input.required<IssueType | IssueTypeRef>();
  plain = input(false, { transform: booleanAttribute });
  protected shown = computed(() => issueTypePresentation(this.type()));
}
