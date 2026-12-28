import { signal } from '@angular/core';
import { linkPath, Point } from '../link-routing';

/** A link being drawn from a job to the one that will wait for it. */
export interface DraftLink {
  from: string;
  /** The job under the pointer, when it may wait for `from`. */
  to: string | null;
  /** The jobs that may wait for `from`. */
  allowed: string[];
  d: string;
}

/** Draws a link from one card to another with the pointer. Escape gives up. */
export class LinkDrawing {
  readonly draft = signal<DraftLink | null>(null);

  constructor(
    private readonly allowedFor: (from: string) => string[],
    private readonly connect: (from: string, to: string) => void,
  ) {}

  start(event: PointerEvent, from: string): void {
    const handle = event.currentTarget as HTMLElement;
    const board = handle.closest<HTMLElement>('[data-board]');
    const source = handle.closest<HTMLElement>('[data-job]');
    if (!board || !source || event.button !== 0) {
      return;
    }
    event.preventDefault();
    const allowed = this.allowedFor(from);
    const edges = source.getBoundingClientRect();
    const start: Point = [edges.right, edges.top + edges.height / 2];

    const move = ({ clientX, clientY }: PointerEvent) => {
      const card = document.elementFromPoint?.(clientX, clientY)?.closest<HTMLElement>('[data-job]') ?? null;
      const name = card?.dataset['job'] ?? null;
      const to = name !== null && allowed.includes(name) ? name : null;
      const target = to === null ? null : card!.getBoundingClientRect();
      const end: Point = target ? [target.left, target.top + target.height / 2] : [clientX, clientY];
      const origin = board.getBoundingClientRect();
      const inBoard = ([x, y]: Point): Point => [x - origin.left + board.scrollLeft, y - origin.top + board.scrollTop];
      this.draft.set({ from, to, allowed, d: linkPath([inBoard(start), inBoard(end)]) });
    };
    const stop = () => {
      this.draft.set(null);
      document.removeEventListener('pointermove', move);
      document.removeEventListener('pointerup', drop);
      document.removeEventListener('pointercancel', stop);
      document.removeEventListener('keydown', giveUp, true);
    };
    const drop = (last: PointerEvent) => {
      move(last);
      const to = this.draft()?.to ?? null;
      stop();
      if (to !== null) {
        this.connect(from, to);
      }
    };
    const giveUp = (key: KeyboardEvent) => {
      if (key.key === 'Escape') {
        key.stopPropagation();
        stop();
      }
    };
    document.addEventListener('pointermove', move);
    document.addEventListener('pointerup', drop);
    document.addEventListener('pointercancel', stop);
    document.addEventListener('keydown', giveUp, true);
    move(event);
  }
}
