import { HttpInterceptorFn } from '@angular/common/http';
import { inject } from '@angular/core';
import { catchError, throwError } from 'rxjs';
import { PasswordPromptService, wantsPassword } from './password-prompt.service';

/** The forms don't know which requests want the password: the server says so, and the request goes again with it. */
export const passwordInterceptor: HttpInterceptorFn = (req, next) => {
  const prompt = inject(PasswordPromptService);
  return next(req).pipe(
    catchError((error: unknown) => {
      if (!wantsPassword(error)) {
        return throwError(() => error);
      }
      const body = (req.body ?? {}) as object;
      return prompt.ask(error, (currentPassword) => next(req.clone({ body: { ...body, currentPassword } })));
    }),
  );
};
