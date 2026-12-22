import { Component } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { NearViewport } from './near-viewport';

@Component({ selector: 'fg-host', imports: [NearViewport], template: `<div fgNearViewport #near="fgNearViewport">@if (near.reached()) {<p>built</p>}</div>` })
class Host {}

describe('NearViewport', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('builds the content when the element comes near the screen, then stops watching', () => {
    const disconnect = vi.fn();
    let report: (entries: { isIntersecting: boolean }[]) => void = () => {};
    vi.stubGlobal(
      'IntersectionObserver',
      class {
        constructor(callback: typeof report) {
          report = callback;
        }
        observe = vi.fn();
        disconnect = disconnect;
      },
    );
    const fixture = TestBed.createComponent(Host);
    const built = () => {
      fixture.detectChanges();
      return fixture.nativeElement.querySelector('p') !== null;
    };

    expect(built()).toBe(false);
    report([{ isIntersecting: false }]);
    expect(built()).toBe(false);
    report([{ isIntersecting: true }]);
    expect(built()).toBe(true);
    expect(disconnect).toHaveBeenCalledTimes(1);
  });

  it('builds everything where the browser cannot tell', () => {
    vi.stubGlobal('IntersectionObserver', undefined);
    const fixture = TestBed.createComponent(Host);
    fixture.detectChanges();

    expect(fixture.nativeElement.querySelector('p')).not.toBeNull();
  });
});
