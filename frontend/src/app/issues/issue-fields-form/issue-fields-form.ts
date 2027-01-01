import { Component, computed, inject, input, model } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Checkbox } from '@masmarino/gabarit/checkbox';
import { DatePicker } from '@masmarino/gabarit/date-picker';
import { GbtInput } from '@masmarino/gabarit/input';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { t } from '../../shared/i18n/translator';
import { IssueField, IssueFieldValue, IssueFieldValues } from '../issue-types/issue-types.service';

/** The values these fields have, as the server takes them: no empty one, and none of another type's fields. */
export const filledValues = (fields: readonly IssueField[], values: IssueFieldValues): IssueFieldValues =>
  Object.fromEntries(fields.filter(({ key }) => isFilled(values[key])).map(({ key }) => [key, values[key]]));

/** An unchecked box is a value: only a field left alone is empty. */
const isFilled = (value: IssueFieldValue | null | undefined): boolean => value !== undefined && value !== null && value !== '';

export const missesRequired = (fields: readonly IssueField[], values: IssueFieldValues): boolean =>
  fields.some((field) => field.required && field.kind !== 'checkbox' && !isFilled(values[field.key]));

/** The inputs of a type's own fields, in the form of an issue. */
@Component({
  selector: 'fg-issue-fields-form',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Checkbox, DatePicker, GbtInput, Select],
  templateUrl: './issue-fields-form.html',
  styleUrl: './issue-fields-form.scss',
})
export class IssueFieldsForm {
  fields = input.required<readonly IssueField[]>();
  values = model.required<IssueFieldValues>();

  protected readonly locale = inject(TranslocoService).activeLang;
  protected rows = computed(() =>
    this.fields().map((field) => ({
      field,
      options: [...(field.required ? [] : [{ value: null, label: t('common.none') }]), ...field.options.map((option) => ({ value: option, label: option }))] as SelectOption<string | null>[],
    })),
  );

  protected text(key: string): string {
    return String(this.values()[key] ?? '');
  }

  protected checked(key: string): boolean {
    return this.values()[key] === true;
  }

  protected set(field: IssueField, value: IssueFieldValue | null): void {
    const { [field.key]: _, ...others } = this.values();
    const parsed = field.kind === 'number' && isFilled(value) ? Number(value) : value;
    this.values.set(isFilled(parsed) && !Number.isNaN(parsed) ? { ...others, [field.key]: parsed! } : others);
  }
}
