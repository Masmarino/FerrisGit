import { HttpClient, provideHttpClient, withInterceptors } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { languageInterceptor } from './language.interceptor';
import { activeLanguage, setActiveLanguage } from './translator';

describe('languageInterceptor', () => {
  it('sends the language the interface is in, even after it changed', () => {
    TestBed.configureTestingModule({ providers: [provideHttpClient(withInterceptors([languageInterceptor])), provideHttpClientTesting()] });
    const http = TestBed.inject(HttpClient);
    const sent = (url: string) => {
      http.get(url).subscribe();
      return TestBed.inject(HttpTestingController).expectOne(url).request.headers.get('Accept-Language');
    };
    const before = activeLanguage();
    try {
      setActiveLanguage('de');
      expect(sent('/api/a')).toBe('de');
      setActiveLanguage('it');
      expect(sent('/api/b')).toBe('it');
    } finally {
      setActiveLanguage(before);
    }
  });
});
