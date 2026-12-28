import { Component, DestroyRef, ElementRef, afterNextRender, afterRenderEffect, inject, input, output, signal } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Icon } from '@masmarino/gabarit/icon';
import { Point, routeLinks, RoutedBox } from '../link-routing';

/** A `needs`: the job `to` waits for the job `from`. */
export interface PipelineLink {
  from: string;
  to: string;
  /** A link of the job under the pointer or with the focus. */
  highlighted: boolean;
  /** `from` is in a later stage than `to`, which the server refuses. */
  invalid: boolean;
}

interface DrawnLink {
  key: string;
  from: string;
  to: string;
  /** Where the button that removes it sits. */
  handle: Point;
  d: string;
  highlighted: boolean;
  invalid: boolean;
}

/** How far a link between two jobs of one stage goes out of the column. */
const RAIL = 20;
const round = (value: number) => Math.round(value * 10) / 10;

/**
 * The links that don't go forward, which the routing leaves out. Two jobs of one stage (the server allows it) sit one
 * above the other: their link is a bracket on the right of the column. One that goes back to an earlier stage, which
 * the server refuses, is a plain curve.
 */
export function backwardPath(from: RoutedBox, to: RoutedBox): string {
  const x1 = from.left + from.width;
  const y1 = from.top + from.height / 2;
  const x2 = to.left + to.width;
  const y2 = to.top + to.height / 2;
  const out = Math.max(x1, x2) + RAIL;
  return `M ${round(x1)} ${round(y1)} C ${round(out)} ${round(y1)}, ${round(out)} ${round(y2)}, ${round(x2)} ${round(y2)}`;
}

/**
 * The links between the jobs of the board, drawn behind the cards. It sits inside the board, measures the cards it
 * finds there by their `data-job`, and redraws whenever the links or the board's size change. It is decorative (the
 * cards say the same thing in words, "Après …"), so it is hidden from assistive technology.
 */
@Component({
  selector: 'fg-pipeline-links',
  standalone: true,
  imports: [Icon, TranslocoPipe],
  template: `
    <svg class="pipeline-links__svg" aria-hidden="true" focusable="false">
      @for (link of drawn(); track link.key) {
        <path [attr.d]="link.d" [class.pipeline-links__hovered]="hovered() === link.key" [attr.data-link]="link.key" [attr.data-highlighted]="link.highlighted || null" [attr.data-invalid]="link.invalid || null" />
      }
      @for (link of drawn(); track link.key) {
        <path class="pipeline-links__reach" [attr.d]="link.d" (mouseenter)="hovered.set(link.key)" (mouseleave)="hovered.set(null)" />
      }
      @if (draft(); as d) {
        <path class="pipeline-links__draft" [attr.d]="d" />
      }
    </svg>
    @for (link of drawn(); track link.key) {
      @if (hovered() === link.key) {
        <!-- For the mouse only: the job's settings do the same with a keyboard. -->
        <button
          type="button"
          class="pipeline-links__remove"
          tabindex="-1"
          [style.left.px]="link.handle[0]"
          [style.top.px]="link.handle[1]"
          [title]="'pipelines.editor.unlink' | transloco: { from: link.from, to: link.to }"
          (mouseenter)="hovered.set(link.key)"
          (mouseleave)="hovered.set(null)"
          (click)="hovered.set(null); removed.emit({ from: link.from, to: link.to })"
        >
          <gbt-icon name="x" />
        </button>
      }
    }
  `,
  styles: `
    :host {
      position: absolute;
      inset: 0;
      z-index: 0;
      pointer-events: none;
    }
    .pipeline-links__svg {
      width: 100%;
      height: 100%;
      overflow: visible;
    }
    path {
      fill: none;
      stroke: color-mix(in srgb, var(--text-secondary) 45%, var(--fg-surface));
      stroke-width: 2;
    }
    path[data-highlighted],
    .pipeline-links__hovered {
      stroke: var(--text-primary);
    }
    /* A link the server refuses, in the red of its problem. */
    path[data-invalid] {
      stroke: var(--color-error-base);
      stroke-dasharray: 4 4;
    }
    /* Wider than the line, to be easy to point at. */
    .pipeline-links__reach {
      stroke: transparent;
      stroke-width: 16;
      pointer-events: stroke;
    }
    .pipeline-links__draft {
      stroke: var(--accent);
    }
    .pipeline-links__remove {
      position: absolute;
      display: grid;
      place-items: center;
      width: 22px;
      height: 22px;
      padding: 0;
      border: 0;
      border-radius: 50%;
      background: var(--text-primary);
      color: var(--fg-surface);
      transform: translate(-50%, -50%);
      font-size: 0.75rem;
      cursor: pointer;
      pointer-events: auto;
    }
  `,
})
export class PipelineLinks {
  links = input.required<PipelineLink[]>();
  /** The path of the link being drawn. */
  draft = input<string | null>(null);
  removed = output<{ from: string; to: string }>();

  protected readonly drawn = signal<DrawnLink[]>([]);
  protected readonly hovered = signal<string | null>(null);
  private host = inject<ElementRef<HTMLElement>>(ElementRef);
  private destroyRef = inject(DestroyRef);

  constructor() {
    afterRenderEffect(() => {
      this.links();
      this.measure();
    });
    // Cards move whenever something above them in their stage changes size (a card that grows, a stage header once its
    // font has loaded), without the board itself changing. So every part of every stage is watched, and the board too
    // for window resizes.
    afterNextRender(() => {
      const board = this.host.nativeElement.parentElement;
      if (!board) return;
      document.fonts?.ready.then(() => this.measure());
      if (typeof ResizeObserver === 'undefined') return;
      const observer = new ResizeObserver(() => this.measure());
      const watch = () => {
        observer.disconnect();
        observer.observe(board);
        board.querySelectorAll('.pipeline-editor__lane, .pipeline-editor__lane > *, [data-job]').forEach((part) => observer.observe(part));
      };
      watch();
      // Cards and stages being added or removed. Not the links being drawn, or every drawing would trigger another.
      const stages = new MutationObserver((changes) => {
        if (changes.some((change) => !this.host.nativeElement.contains(change.target))) watch();
      });
      stages.observe(board, { childList: true, subtree: true });
      this.destroyRef.onDestroy(() => {
        observer.disconnect();
        stages.disconnect();
      });
    });
  }

  private measure(): void {
    const board = this.host.nativeElement.parentElement;
    if (!board) return;
    const origin = board.getBoundingClientRect();
    const boxes = new Map<string, RoutedBox>();
    board.querySelectorAll<HTMLElement>('.pipeline-editor__lane').forEach((lane, column) =>
      lane.querySelectorAll<HTMLElement>('[data-job]').forEach((card) => {
        const rect = card.getBoundingClientRect();
        const id = card.dataset['job'] ?? '';
        boxes.set(id, { id, column, left: rect.left - origin.left + board.scrollLeft, top: rect.top - origin.top + board.scrollTop, width: rect.width, height: rect.height });
      }),
    );
    const routes = new Map(routeLinks([...boxes.values()], this.links()).map((link) => [`${link.from}->${link.to}`, link]));
    const drawn = this.links().flatMap((link) => {
      const from = boxes.get(link.from);
      const to = boxes.get(link.to);
      const key = `${link.from}->${link.to}`;
      if (!from || !to) {
        return [];
      }
      const route = routes.get(key);
      const handle: Point = route?.handle ?? [Math.max(from.left + from.width, to.left + to.width) + RAIL * 0.75, (from.top + from.height / 2 + to.top + to.height / 2) / 2];
      return [{ key, from: link.from, to: link.to, d: route?.d ?? backwardPath(from, to), handle, highlighted: link.highlighted, invalid: link.invalid }];
    });
    // Highlighted links last, so that they are drawn over the others where they cross.
    this.drawn.set([...drawn.filter((link) => !link.highlighted), ...drawn.filter((link) => link.highlighted)]);
  }
}
