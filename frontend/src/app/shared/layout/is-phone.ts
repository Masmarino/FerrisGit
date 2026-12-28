import { DOCUMENT } from '@angular/common';
import { DestroyRef, inject, Signal, signal } from '@angular/core';

/** The width below which the pages take their phone layout, also in the style sheets. */
const PHONE = '(max-width: 768px)';

/** Whether the page shows on a phone, for what a style sheet can't rearrange. */
export function injectIsPhone(): Signal<boolean> {
  const query = inject(DOCUMENT).defaultView?.matchMedia?.(PHONE);
  const isPhone = signal(query?.matches ?? false);
  if (query) {
    const update = () => isPhone.set(query.matches);
    query.addEventListener('change', update);
    inject(DestroyRef).onDestroy(() => query.removeEventListener('change', update));
  }
  return isPhone.asReadonly();
}
