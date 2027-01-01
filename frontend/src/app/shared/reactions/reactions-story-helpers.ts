import { HttpRequest, HttpResponse, provideHttpClient, withInterceptors } from '@angular/common/http';
import { NEVER, of } from 'rxjs';
import { Reaction } from './reactions.store';

/** An API that only knows reactions: it always answers these. */
export const fakeReactionsApi = (reactions: Reaction[]) =>
  provideHttpClient(withInterceptors([(request: HttpRequest<unknown>) => (request.url.includes('/reactions') ? of(new HttpResponse({ body: reactions })) : NEVER)]));
