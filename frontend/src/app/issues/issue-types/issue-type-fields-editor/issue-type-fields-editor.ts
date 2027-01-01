import { Component, model } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { Checkbox } from '@masmarino/gabarit/checkbox';
import { GbtInput } from '@masmarino/gabarit/input';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { Textarea } from '@masmarino/gabarit/textarea';
import { t } from '../../../shared/i18n/translator';
import { IssueField, IssueFieldKind } from '../issue-types.service';

/** A field as it is typed: its options one per line. */
export interface FieldDraft {
  /** Tells the rows apart, a new field having no key yet. */
  id: number;
  key: string;
  name: string;
  kind: IssueFieldKind;
  required: boolean;
  options: string;
}

let nextId = 0;

export const fieldDrafts = (fields: readonly IssueField[]): FieldDraft[] => fields.map((field) => ({ ...field, id: nextId++, options: field.options.join('\n') }));

export const fieldsOf = (drafts: readonly FieldDraft[]): IssueField[] =>
  drafts.map(({ key, name, kind, required, options }) => ({
    key,
    name: name.trim(),
    kind,
    required,
    options:
      kind === 'select'
        ? options
            .split('\n')
            .map((option) => option.trim())
            .filter((option) => option !== '')
        : [],
  }));

/** The fields of a type: their names, kinds, choices and order. */
@Component({
  selector: 'fg-issue-type-fields-editor',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Button, Checkbox, GbtInput, Select, Textarea],
  templateUrl: './issue-type-fields-editor.html',
  styleUrl: './issue-type-fields-editor.scss',
})
export class IssueTypeFieldsEditor {
  fields = model.required<FieldDraft[]>();

  protected readonly kinds: SelectOption<IssueFieldKind>[] = [
    { value: 'text', label: t('issueTypes.fieldKinds.text') },
    { value: 'number', label: t('issueTypes.fieldKinds.number') },
    { value: 'date', label: t('issueTypes.fieldKinds.date') },
    { value: 'select', label: t('issueTypes.fieldKinds.select') },
    { value: 'checkbox', label: t('issueTypes.fieldKinds.checkbox') },
    { value: 'url', label: t('issueTypes.fieldKinds.url') },
  ];

  protected add(): void {
    this.fields.update((fields) => [...fields, { id: nextId++, key: '', name: '', kind: 'text', required: false, options: '' }]);
  }

  protected change(id: number, changes: Partial<FieldDraft>): void {
    this.fields.update((fields) => fields.map((field) => (field.id === id ? { ...field, ...changes } : field)));
  }

  protected remove(id: number): void {
    this.fields.update((fields) => fields.filter((field) => field.id !== id));
  }

  protected move(index: number, by: 1 | -1): void {
    this.fields.update((fields) => {
      const next = [...fields];
      [next[index], next[index + by]] = [next[index + by], next[index]];
      return next;
    });
  }
}
