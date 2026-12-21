import { DestroyRef, Directive, ElementRef, inject, output, signal } from '@angular/core';

/** How far ahead of the screen content is built, so that scrolling at a normal pace never shows it missing. */
const MARGIN = '1200px 0px';

/**
 * Tells when an element comes near the screen, once: `#near="fgNearViewport"`, then `@if (near.reached())` around what is
 * expensive to build. The element needs a height until then, or a whole list of them is on screen at once.
 */
@Directive({ selector: '[fgNearViewport]', exportAs: 'fgNearViewport' })
export class NearViewport {
  readonly reached = signal(false);
  /** Same moment, for a host that has something to do. Never sent where the browser can't tell. */
  readonly nearViewport = output<void>();

  constructor() {
    if (typeof IntersectionObserver === 'undefined') {
      this.reached.set(true);
      return;
    }
    // The page scrolls inside the shell, where `rootMargin` has no effect: `scrollMargin` does it there.
    const options: IntersectionObserverInit & { scrollMargin: string } = { rootMargin: MARGIN, scrollMargin: MARGIN };
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        observer.disconnect();
        this.reached.set(true);
        this.nearViewport.emit();
      }
    }, options);
    observer.observe(inject<ElementRef<HTMLElement>>(ElementRef).nativeElement);
    inject(DestroyRef).onDestroy(() => observer.disconnect());
  }
}
