import { TestBed } from '@angular/core/testing';
import { INCIDENT } from '../issue-type-fixtures';
import { filledValues, IssueFieldsForm, missesRequired } from './issue-fields-form';

describe('IssueFieldsForm', () => {
  const [severity, users, , report, announced] = INCIDENT.fields;

  it('has an input per field, and leaves an emptied one out', async () => {
    const fixture = TestBed.createComponent(IssueFieldsForm);
    fixture.componentRef.setInput('fields', INCIDENT.fields);
    fixture.componentRef.setInput('values', { users: 12 });
    fixture.detectChanges();
    await fixture.whenStable();
    const el = fixture.nativeElement as HTMLElement;
    expect(Array.from(el.querySelectorAll('[data-field]'), (field) => field.getAttribute('data-field'))).toEqual(['severity', 'users', 'seen-on', 'report', 'public']);

    const type = (key: string, value: string) => {
      const input = el.querySelector<HTMLInputElement>(`[data-field="${key}"] input`)!;
      input.value = value;
      input.dispatchEvent(new Event('input'));
    };
    type('report', 'https://example.com');
    type('users', '');
    el.querySelector<HTMLInputElement>('[data-field="public"] input')!.click();
    expect(fixture.componentInstance.values()).toEqual({ report: 'https://example.com', public: true });
    type('users', '0');
    expect(fixture.componentInstance.values()['users']).toBe(0);
  });

  it('requires a value, zero and an unchecked box being ones', () => {
    expect(missesRequired([severity], {})).toBe(true);
    expect(missesRequired([severity], { severity: '' })).toBe(true);
    expect(missesRequired([{ ...users, required: true }], { users: 0 })).toBe(false);
    expect(missesRequired([{ ...announced, required: true }], {})).toBe(false);
  });

  it('sends only the filled fields of the type', () => {
    expect(filledValues([severity, report, announced], { severity: 'Haute', report: '', public: false, other: 1 })).toEqual({ severity: 'Haute', public: false });
  });
});
