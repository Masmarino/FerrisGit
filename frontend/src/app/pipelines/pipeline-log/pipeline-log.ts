import { Component, computed, input } from '@angular/core';

/** Numbered lines of a log, with those that matter marked. Kept to a few nodes, as a log can have thousands of lines. */
@Component({
  selector: 'fg-pipeline-log',
  standalone: true,
  template: `
    <div class="pipeline-log__numbers" aria-hidden="true">
      @for (line of marked(); track line) {
        <span class="pipeline-log__mark" [style.--row]="line"></span>
      }
      <pre>{{ numbers() }}</pre>
    </div>
    <div class="pipeline-log__text">
      @for (line of marked(); track line) {
        <span class="pipeline-log__mark" [style.--row]="line"></span>
      }
      <pre>{{ text() }}</pre>
    </div>
  `,
  styleUrl: './pipeline-log.scss',
})
export class PipelineLog {
  lines = input.required<string[]>();
  /** What the first line is numbered. */
  firstNumber = input(1);
  /** Indexes in `lines`. */
  marked = input<number[]>([]);

  protected text = computed(() => this.lines().join('\n'));
  protected numbers = computed(() =>
    this.lines()
      .map((_, i) => this.firstNumber() + i)
      .join('\n'),
  );
}
