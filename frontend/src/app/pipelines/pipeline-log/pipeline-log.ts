import { Component, computed, input } from '@angular/core';

/** The height of a line, in rem: the marks are placed by it. */
const LINE_HEIGHT = 1.25;

/** Numbered lines of a log, with those that matter marked. Kept to a few nodes, as a log can have thousands of lines. */
@Component({
  selector: 'fg-pipeline-log',
  standalone: true,
  template: `
    <pre class="pipeline-log__numbers" aria-hidden="true">{{ numbers() }}</pre>
    <div class="pipeline-log__text">
      @for (top of marks(); track top) {
        <span class="pipeline-log__mark" [style.top.rem]="top"></span>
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
  protected marks = computed(() => this.marked().map((index) => index * LINE_HEIGHT));
}
