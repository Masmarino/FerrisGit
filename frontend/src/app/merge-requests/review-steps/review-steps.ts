import { Component, input } from '@angular/core';
import { Icon } from '@masmarino/gabarit/icon';

export interface ReviewStep {
  /** `waiting` is where the merge request stands, `failed` what stops it. */
  state: 'done' | 'waiting' | 'failed' | 'todo';
  text: string;
  /** Marks the step of the reviews. */
  review?: boolean;
}

/** The way of a merge request to its target branch, one step after the other. */
@Component({
  selector: 'fg-review-steps',
  standalone: true,
  imports: [Icon],
  template: `
    <ol class="review-steps">
      @for (step of steps(); track $index) {
        <li class="review-steps__step" [attr.data-state]="step.state">
          <span class="review-steps__mark" aria-hidden="true">
            @if (step.state === 'done') {
              <gbt-icon name="check" />
            } @else if (step.state === 'failed') {
              <gbt-icon name="x" />
            }
          </span>
          <span [attr.data-review-status]="step.review ? '' : null">{{ step.text }}</span>
        </li>
      }
    </ol>
  `,
  styleUrl: './review-steps.scss',
})
export class ReviewSteps {
  steps = input.required<ReviewStep[]>();
}
