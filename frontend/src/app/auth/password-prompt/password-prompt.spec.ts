import { HttpClient, HttpErrorResponse, provideHttpClient, withInterceptors } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { PasswordPrompt } from './password-prompt';
import { passwordInterceptor } from './password.interceptor';

const REQUIRED = { error: 'currentPassword is required' };
const INCORRECT = { error: 'current password is incorrect' };
const refused = { status: 400, statusText: 'Bad Request' };

function setup() {
  TestBed.configureTestingModule({ providers: [provideHttpClient(withInterceptors([passwordInterceptor])), provideHttpClientTesting()] });
  const fixture = TestBed.createComponent(PasswordPrompt);
  const http = TestBed.inject(HttpTestingController);
  const el = fixture.nativeElement as HTMLElement;
  const result = vi.fn();
  const failure = vi.fn();
  TestBed.inject(HttpClient).post('/api/tokens', { name: 'laptop' }).subscribe({ next: result, error: failure });
  const settle = async () => {
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();
  };
  const type = async (password: string) => {
    const field = el.querySelector<HTMLInputElement>('input[autocomplete="current-password"]')!;
    field.value = password;
    field.dispatchEvent(new Event('input'));
    await settle();
  };
  const submit = async () => {
    el.querySelector('form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await settle();
  };
  return { http, el, result, failure, settle, type, submit };
}

describe('PasswordPrompt', () => {
  it('stays closed when the server asks for nothing', async () => {
    const { http, el, result, settle } = setup();

    http.expectOne('/api/tokens').flush({ id: 't1' });
    await settle();

    expect(result).toHaveBeenCalledWith({ id: 't1' });
    expect(el.querySelector('gbt-modal')).toBeNull();
  });

  it('asks for the password, then sends the same request with it', async () => {
    const { http, el, result, failure, settle, type, submit } = setup();

    http.expectOne('/api/tokens').flush(REQUIRED, refused);
    await settle();
    expect(el.textContent).toContain('Confirmez votre mot de passe');
    expect(failure).not.toHaveBeenCalled();

    await type('hunter22');
    await submit();
    const again = http.expectOne('/api/tokens');
    expect(again.request.body).toEqual({ name: 'laptop', currentPassword: 'hunter22' });
    again.flush({ id: 't1' });
    await settle();

    expect(result).toHaveBeenCalledExactlyOnceWith({ id: 't1' });
    expect(el.querySelector('gbt-modal')).toBeNull();
  });

  it('says that the password is wrong and lets try again', async () => {
    const { http, el, result, failure, settle, type, submit } = setup();
    http.expectOne('/api/tokens').flush(REQUIRED, refused);
    await settle();

    await type('nope');
    await submit();
    http.expectOne('/api/tokens').flush(INCORRECT, refused);
    await settle();
    expect(el.textContent).toContain('Mot de passe actuel incorrect.');
    expect(failure).not.toHaveBeenCalled();

    await type('hunter22');
    expect(el.textContent).not.toContain('Mot de passe actuel incorrect.');
    await submit();
    http.expectOne('/api/tokens').flush({ id: 't1' });
    expect(result).toHaveBeenCalledOnce();
  });

  it('sends nothing without a password', async () => {
    const { http, el, settle, submit } = setup();
    http.expectOne('/api/tokens').flush(REQUIRED, refused);
    await settle();

    await submit();

    expect(el.textContent).toContain('Saisissez votre mot de passe');
    http.expectNone('/api/tokens');
  });

  it('fails the request when the dialog is closed, and when the server refuses it for another reason', async () => {
    const first = setup();
    first.http.expectOne('/api/tokens').flush(REQUIRED, refused);
    await first.settle();
    Array.from(first.el.querySelectorAll('button')).find((button) => button.textContent?.trim() === 'Annuler')!.click();
    await first.settle();
    expect(first.failure).toHaveBeenCalledOnce();
    expect(first.el.querySelector('gbt-modal')).toBeNull();

    TestBed.resetTestingModule();
    const second = setup();
    second.http.expectOne('/api/tokens').flush(REQUIRED, refused);
    await second.settle();
    await second.type('hunter22');
    await second.submit();
    second.http.expectOne('/api/tokens').flush({ error: 'too many attempts' }, { status: 429, statusText: 'Too Many Requests' });
    await second.settle();
    expect((second.failure.mock.calls[0][0] as HttpErrorResponse).status).toBe(429);
    expect(second.el.querySelector('gbt-modal')).toBeNull();
  });
});
