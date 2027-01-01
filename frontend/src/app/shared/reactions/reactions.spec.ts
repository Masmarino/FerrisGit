import { Component, inject } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { MeService } from '../../shell/me.service';
import { Reactions } from './reactions';
import { Reaction, ReactionsStore } from './reactions.store';

@Component({
  imports: [Reactions],
  providers: [ReactionsStore],
  template: `<fg-reactions class="description" [commentId]="null" /><fg-reactions class="comment" commentId="c1" />`,
})
class Page {
  store = inject(ReactionsStore);
}

describe('Reactions', () => {
  const ana = { id: 'u1', username: 'ana' };
  const bob = { id: 'u2', username: 'bob' };
  const reactions: Reaction[] = [
    { commentId: null, name: 'thumbs_up', emoji: '👍', users: [bob, ana] },
    { commentId: 'c1', name: 'heart', emoji: '❤️', users: [bob] },
  ];
  const toast = { show: vi.fn() };
  let http: HttpTestingController;

  function render() {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), { provide: MeService, useValue: { id: signal('u1') } }, { provide: GbtToastService, useValue: toast }],
    });
    http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(Page);
    fixture.componentInstance.store.load('/api/things/1');
    fixture.detectChanges();
    const el = fixture.nativeElement as HTMLElement;
    const answer = (method: string, url: string, body: Reaction[]) => {
      http.expectOne({ method, url }).flush(body);
      fixture.detectChanges();
    };
    const chips = (part: string) => Array.from(el.querySelectorAll<HTMLButtonElement>(`.${part} .reactions__chip:not(.reactions__add)`));
    return { fixture, el, answer, chips };
  }

  afterEach(() => http.verify());

  it('shows nothing until they are loaded, then those of each text', () => {
    const { el, answer, chips } = render();
    expect(el.querySelector('button')).toBeNull();
    answer('GET', '/api/things/1/reactions', reactions);

    expect(chips('description').map((chip) => chip.textContent!.replace(/\s/g, ''))).toEqual(['👍2']);
    expect(chips('description')[0].getAttribute('aria-pressed')).toBe('true');
    expect(chips('description')[0].title).toContain('bob, ana');
    expect(chips('comment')[0].getAttribute('aria-pressed')).toBe('false');
  });

  it('adds to a reaction and takes it back', () => {
    const { answer, chips } = render();
    answer('GET', '/api/things/1/reactions', reactions);

    chips('comment')[0].click();
    answer('PUT', '/api/things/1/comments/c1/reactions/heart', [{ ...reactions[1], users: [bob, ana] }]);
    expect(chips('comment')[0].getAttribute('aria-pressed')).toBe('true');

    chips('comment')[0].click();
    answer('DELETE', '/api/things/1/comments/c1/reactions/heart', []);
    expect(chips('comment')).toEqual([]);
  });

  it('offers every reaction behind its button', () => {
    const { fixture, el, answer } = render();
    answer('GET', '/api/things/1/reactions', reactions);

    const add = el.querySelector<HTMLButtonElement>('.description .reactions__add')!;
    add.click();
    fixture.detectChanges();
    const choices = Array.from(el.querySelectorAll<HTMLButtonElement>('.description .reactions__choice'));
    expect(choices.length).toBe(8);
    expect(choices.filter((choice) => choice.getAttribute('aria-pressed') === 'true').map((choice) => choice.textContent)).toEqual(['👍']);

    choices[6].click();
    answer('PUT', '/api/things/1/reactions/rocket', reactions);
    expect(el.querySelector('.reactions__choice')).toBeNull();
  });

  it('keeps the answer to the last click, and says when one fails', () => {
    const { fixture, answer, chips } = render();
    answer('GET', '/api/things/1/reactions', reactions);

    chips('description')[0].click();
    const first = http.expectOne('/api/things/1/reactions/thumbs_up');
    chips('comment')[0].click();
    answer('PUT', '/api/things/1/comments/c1/reactions/heart', reactions);
    first.flush([]);
    fixture.detectChanges();
    expect(chips('description').length).toBe(1);

    chips('comment')[0].click();
    http.expectOne('/api/things/1/comments/c1/reactions/heart').flush(null, { status: 500, statusText: 'Error' });
    expect(toast.show).toHaveBeenCalled();
  });
});
