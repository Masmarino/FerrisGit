import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { TranslocoHttpLoader } from './transloco-loader';

describe('TranslocoHttpLoader', () => {
  it('asks the server for the language file even when the browser holds one, which may be of an older version', () => {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting()] });
    const translations: unknown[] = [];
    TestBed.inject(TranslocoHttpLoader).getTranslation('fr').subscribe((file) => translations.push(file));

    const call = TestBed.inject(HttpTestingController).expectOne('/i18n/fr.json');
    expect(call.request.cache).toBe('no-cache');
    call.flush({ hello: 'Bonjour' });
    expect(translations).toEqual([{ hello: 'Bonjour' }]);
  });
});
