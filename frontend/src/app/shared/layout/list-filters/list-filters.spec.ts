import { TestBed } from '@angular/core/testing';
import { ListFilters } from './list-filters';

describe('ListFilters', () => {
  function setup(active = false) {
    const fixture = TestBed.createComponent(ListFilters);
    fixture.componentRef.setInput('active', active);
    fixture.detectChanges();
    const el: HTMLElement = fixture.nativeElement;
    return { fixture, isOpen: () => el.querySelector('.list-filters__fields--open') !== null, toggle: () => el.querySelector('button')!.click() };
  }

  it('unfolds and folds the filters', () => {
    const { fixture, isOpen, toggle } = setup();
    expect(isOpen()).toBe(false);

    toggle();
    fixture.detectChanges();
    expect(isOpen()).toBe(true);

    toggle();
    fixture.detectChanges();
    expect(isOpen()).toBe(false);
  });

  it('keeps in sight a filter that is set', () => {
    expect(setup(true).isOpen()).toBe(true);
  });
});
