import { HttpErrorResponse, HttpEvent } from '@angular/common/http';
import { Injectable, signal } from '@angular/core';
import { Observable, Subscriber } from 'rxjs';

interface Pending {
  send: (password: string) => Observable<HttpEvent<unknown>>;
  /** What the request failed with, and what it fails with for good when the dialog is closed. */
  refusal: HttpErrorResponse;
  answer: Subscriber<HttpEvent<unknown>>;
}

function messageOf(error: unknown): string | null {
  return error instanceof HttpErrorResponse && error.status === 400 ? ((error.error as { error?: string } | null)?.error ?? null) : null;
}

/** Whether the server refused a request only because it wants the password with it. */
export function wantsPassword(error: unknown): error is HttpErrorResponse {
  return messageOf(error) === 'currentPassword is required';
}

/** Asks for the password of whoever is signed in, before what gives lasting access to the account. */
@Injectable({ providedIn: 'root' })
export class PasswordPromptService {
  private pending = signal<Pending | null>(null);
  readonly isOpen = signal(false);
  readonly busy = signal(false);
  readonly failure = signal<'wrong' | null>(null);

  /** Sends the request again with the password that is typed, as many times as it takes to get it right. */
  ask(refusal: HttpErrorResponse, send: Pending['send']): Observable<HttpEvent<unknown>> {
    return new Observable((answer) => {
      if (this.pending()) {
        answer.error(refusal);
        return;
      }
      const pending = { send, refusal, answer };
      this.pending.set(pending);
      this.failure.set(null);
      this.isOpen.set(true);
      return () => {
        if (this.pending() === pending) {
          this.close();
        }
      };
    });
  }

  confirm(password: string): void {
    const pending = this.pending();
    if (!pending || this.busy()) {
      return;
    }
    this.busy.set(true);
    this.failure.set(null);
    pending.send(password).subscribe({
      next: (event) => pending.answer.next(event),
      error: (error: unknown) => {
        if (messageOf(error) === 'current password is incorrect') {
          this.busy.set(false);
          this.failure.set('wrong');
          return;
        }
        this.close();
        pending.answer.error(error);
      },
      complete: () => {
        this.close();
        pending.answer.complete();
      },
    });
  }

  cancel(): void {
    const pending = this.pending();
    if (pending && !this.busy()) {
      this.close();
      pending.answer.error(pending.refusal);
    }
  }

  private close(): void {
    this.pending.set(null);
    this.isOpen.set(false);
    this.busy.set(false);
  }
}
