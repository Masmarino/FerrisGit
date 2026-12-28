import { Component, input } from '@angular/core';
import { Icon } from '@masmarino/gabarit/icon';

export interface ReviewStep {
  /** `waiting` is where the merge request stands, `failed` what stops it. */
  state: 'done' | 'waiting' | 'failed' | 'todo';
  text: string;
  detail?: string;
  /** Marks the step of the reviews. */
  review?: boolean;
}

/** The way of a merge request to its target branch, one step after the other. */
@Component({
  selector: 'fg-review-steps',
  standalone: true,
  imports: [Icon],
  template: `
    <ol class="review-steps" [class.review-steps--stacked]="stacked()">
      @for (step of steps(); track $index) {
        <li class="review-steps__step" [attr.data-state]="step.state">
          <span class="review-steps__mark" aria-hidden="true">
            @if (step.state === 'done') {
              <gbt-icon name="check" />
            } @else if (step.state === 'failed') {
              <gbt-icon name="x" />
            }
          </span>
          <span class="review-steps__text" [attr.data-review-status]="step.review ? '' : null">
            {{ step.text }}
            @if (step.detail) {
              <span class="review-steps__detail">{{ step.detail }}</span>
            }
          </span>
        </li>
      }
    </ol>
  `,
  styleUrl: './review-steps.scss',
})
export class ReviewSteps {
  steps = input.required<ReviewStep[]>();
  /** One under the other, on a phone. */
  stacked = input(false);
}
