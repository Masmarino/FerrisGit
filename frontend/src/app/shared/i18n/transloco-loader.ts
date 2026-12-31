import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Translation, TranslocoLoader } from '@jsverse/transloco';
import { Observable } from 'rxjs';

/** Loads a language's file only when that language is used: one file per language, served with the application. */
@Injectable({ providedIn: 'root' })
export class TranslocoHttpLoader implements TranslocoLoader {
  private readonly http = inject(HttpClient);

  getTranslation(lang: string): Observable<Translation> {
    // Asks the server each time, which answers 304 when nothing changed: a file kept from an older version would leave the
    // interface showing the keys of its new texts.
    return this.http.get<Translation>(`/i18n/${lang}.json`, { cache: 'no-cache' });
  }
}
