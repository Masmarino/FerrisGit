import { TestBed } from '@angular/core/testing';
import { provideHttpClient } from '@angular/common/http';
import { provideHttpClientTesting } from '@angular/common/http/testing';
import { IssueFormModal } from './issue-form-modal';

class FakeViewport extends EventTarget {
  height = 760;
  offsetTop = 0;
  scale = 1;
}

describe('IssueFormModal', () => {
  afterEach(() => vi.unstubAllGlobals());

  function setup(viewport: FakeViewport | null) {
    vi.stubGlobal('visualViewport', viewport);
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting()] });
    const fixture = TestBed.createComponent(IssueFormModal);
    fixture.componentRef.setInput('repositoryId', 'repo-1');
    fixture.detectChanges();
    const form = (fixture.nativeElement as HTMLElement).querySelector<HTMLElement>('.issue-form')!;
    const area = () => [form.style.getPropertyValue('--issue-form-height'), form.style.getPropertyValue('--issue-form-top')];
    return { fixture, area };
  }

  it('follows what the keyboard of a phone leaves of the screen', () => {
    const viewport = new FakeViewport();
    const { fixture, area } = setup(viewport);
    expect(area()).toEqual(['760px', '0px']);

    viewport.height = 420;
    viewport.dispatchEvent(new Event('resize'));
    fixture.detectChanges();
    expect(area()).toEqual(['420px', '0px']);

    viewport.offsetTop = 80;
    viewport.dispatchEvent(new Event('scroll'));
    fixture.detectChanges();
    expect(area()).toEqual(['420px', '80px']);
  });

  it('keeps its size when the page is zoomed in', () => {
    const viewport = new FakeViewport();
    const { fixture, area } = setup(viewport);

    viewport.scale = 2;
    viewport.height = 380;
    viewport.dispatchEvent(new Event('resize'));
    fixture.detectChanges();
    expect(area()).toEqual(['', '']);
  });

  it('stops listening once closed', () => {
    const viewport = new FakeViewport();
    const removed = vi.spyOn(viewport, 'removeEventListener');
    const { fixture } = setup(viewport);

    fixture.destroy();
    expect(removed.mock.calls.map(([type]) => type)).toEqual(['resize', 'scroll']);
  });

  it('opens in a browser that cannot tell the visible area', () => {
    expect(setup(null).area()).toEqual(['', '']);
  });
});
