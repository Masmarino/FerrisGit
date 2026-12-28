import { Component, ElementRef, inject, input, output, viewChild } from '@angular/core';
import { Button } from '@masmarino/gabarit/button';
import { TranslocoPipe } from '@jsverse/transloco';

/** What the editor shows beside the board: it hides none of it. On a phone it covers the page. */
@Component({
  selector: 'fg-editor-panel',
  standalone: true,
  imports: [Button, TranslocoPipe],
  template: `
    <header class="editor-panel__header">
      <h2 #title tabindex="-1" id="editor-panel-title">{{ heading() }}</h2>
      <ng-content select="[panel-actions]" />
      <gbt-button variant="ghost" size="small" [iconOnly]="true" iconName="x" [ariaLabel]="'common.close' | transloco" (clicked)="closed.emit()" />
    </header>
    <div class="editor-panel__body"><ng-content /></div>
  `,
  styles: `
    :host {
      display: flex;
      flex-direction: column;
      min-height: 0;
      height: 100%;
    }
    .editor-panel__header {
      display: flex;
      flex: none;
      align-items: center;
      gap: 0.5rem;
      padding: 0.625rem 0.75rem 0.625rem 1.25rem;
      border-bottom: 1px solid var(--gbt-hairline);
    }
    h2 {
      flex: 1 1 auto;
      min-width: 0;
      margin: 0;
      overflow: hidden;
      font-size: 1rem;
      text-overflow: ellipsis;
      white-space: nowrap;
      outline: none;
    }
    .editor-panel__body {
      flex: 1 1 auto;
      min-height: 0;
      overflow-y: auto;
      padding: 1rem 1.25rem 1.5rem;
      scrollbar-width: thin;
    }
  `,
  host: { role: 'region', 'aria-labelledby': 'editor-panel-title', '(keydown.escape)': 'onEscape($event)' },
})
export class EditorPanel {
  heading = input.required<string>();
  closed = output<void>();

  private title = viewChild.required<ElementRef<HTMLElement>>('title');
  private host = inject<ElementRef<HTMLElement>>(ElementRef);

  /** So that a keyboard or a screen reader goes on from what just opened. */
  focusHeading(): void {
    this.host.nativeElement.querySelector('.editor-panel__body')!.scrollTop = 0;
    this.title().nativeElement.focus({ preventScroll: true });
  }

  protected onEscape(event: Event): void {
    if (!event.defaultPrevented) {
      this.closed.emit();
    }
  }
}
