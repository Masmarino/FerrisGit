import { TestBed } from '@angular/core/testing';
import { LabelTag } from './label-tag';

describe('LabelTag', () => {
  function render(name: string): HTMLElement {
    const fixture = TestBed.createComponent(LabelTag);
    fixture.componentRef.setInput('name', name);
    fixture.componentRef.setInput('color', '#dc2626');
    fixture.detectChanges();
    return fixture.nativeElement as HTMLElement;
  }

  it('shows the scope apart, the whole name still there to read', () => {
    const el = render('Priority/High');
    expect(el.querySelector('.label-tag__scope')!.textContent!.trim()).toBe('Priority');
    expect(el.querySelector('.label-tag__value')!.textContent).toBe('High');
    expect(el.textContent!.replace(/\s/g, '')).toBe('Priority/High');
    expect(el.title).toBe('Priority/High');
  });

  it('shows a plain label as one tag', () => {
    const el = render('UI / UX');
    expect(el.querySelector('.label-tag__value')).toBeNull();
    expect(el.querySelector('gbt-tag')!.textContent!.trim()).toBe('UI / UX');
  });
});
