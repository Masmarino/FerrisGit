import { Component, computed, inject, input, OnInit, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { Icon } from '@masmarino/gabarit/icon';
import { GbtInput } from '@masmarino/gabarit/input';
import { Modal } from '@masmarino/gabarit/modal';
import { Select, SelectOption } from '@masmarino/gabarit/select';
import { Textarea } from '@masmarino/gabarit/textarea';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { ColorPalette, PALETTE } from '../../../shared/color-palette/color-palette';
import { t } from '../../../shared/i18n/translator';
import { MarkdownEditor } from '../../../shared/markdown-editor/markdown-editor';
import { issueTypePresentation } from '../../issue-kind';
import { fieldDrafts, FieldDraft, fieldsOf, IssueTypeFieldsEditor } from '../issue-type-fields-editor/issue-type-fields-editor';
import { IssueTypeBadge } from '../issue-type-badge/issue-type-badge';
import { IssueLevel, IssueType, IssueTypeOwner, IssueTypeRef, IssueTypesService } from '../issue-types.service';

/** Those the server accepts. */
export const ISSUE_TYPE_ICONS: readonly string[] = [
  'bug',
  'sparkles',
  'square-check',
  'layers',
  'list-todo',
  'circle-dot',
  'activity',
  'alert-circle',
  'alert-triangle',
  'book-open',
  'calendar',
  'circle-help',
  'clock',
  'code',
  'download',
  'file',
  'flag',
  'flask-conical',
  'git-branch',
  'globe',
  'image',
  'info',
  'key',
  'link',
  'lock',
  'mail',
  'message-circle',
  'refresh-cw',
  'server',
  'settings',
  'shield-alert',
  'shield-check',
  'smartphone',
  'star',
  'tag',
  'terminal',
];

let nextId = 0;

/** Creates a type, changes one, or redefines an inherited one where it is opened. */
@Component({
  selector: 'fg-issue-type-form-modal',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Button, ColorPalette, GbtInput, Icon, IssueTypeBadge, IssueTypeFieldsEditor, MarkdownEditor, Modal, Select, Textarea],
  templateUrl: './issue-type-form-modal.html',
  styleUrl: './issue-type-form-modal.scss',
})
export class IssueTypeFormModal implements OnInit {
  owner = input.required<IssueTypeOwner>();
  /** Read once. Without it, the form creates a type. */
  type = input<IssueType | null>(null);
  /** With every type of the owner. */
  saved = output<IssueType[]>();
  closed = output<void>();

  private service = inject(IssueTypesService);
  private toast = inject(GbtToastService);

  protected readonly icons = ISSUE_TYPE_ICONS.map((icon) => ({ icon, label: t('issueTypes.iconNamed', { name: icon.replaceAll('-', ' ') }) }));
  protected readonly iconGroup = `issue-type-icon-${nextId++}`;
  protected readonly levelOptions: SelectOption<IssueLevel>[] = [
    { value: 'epic', label: t('issueTypes.levels.epic') },
    { value: 'standard', label: t('issueTypes.levels.standard') },
    { value: 'subtask', label: t('issueTypes.levels.subtask') },
  ];

  protected name = signal('');
  protected nameTouched = signal(false);
  protected description = signal('');
  protected icon = signal('circle-dot');
  protected color = signal(PALETTE[5].color);
  protected level = signal<IssueLevel>('standard');
  protected template = signal('');
  protected fields = signal<FieldDraft[]>([]);
  protected saving = signal(false);

  protected nameError = computed(() => (this.nameTouched() && this.name().trim() === '' ? t('issueTypes.nameRequired') : null));
  protected canSubmit = computed(
    () => this.name().trim() !== '' && this.fields().every((field) => field.name.trim() !== '' && (field.kind !== 'select' || field.options.trim() !== '')) && !this.saving(),
  );
  protected preview = computed<IssueTypeRef>(() => ({
    key: '',
    name: this.name().trim() || t('issueTypes.namePlaceholder'),
    icon: this.icon(),
    color: this.color(),
    level: this.level(),
    builtIn: false,
  }));

  ngOnInit(): void {
    const type = this.type();
    if (type) {
      this.name.set(issueTypePresentation(type).label);
      this.description.set(type.description);
      this.icon.set(type.icon);
      this.color.set(type.color);
      this.level.set(type.level);
      this.template.set(type.template);
      this.fields.set(fieldDrafts(type.fields));
    }
  }

  protected submit(): void {
    if (!this.canSubmit()) {
      this.nameTouched.set(true);
      return;
    }
    const definition = {
      name: this.name().trim(),
      description: this.description().trim(),
      icon: this.icon(),
      color: this.color(),
      level: this.level(),
      template: this.template(),
      fields: fieldsOf(this.fields()),
    };
    const type = this.type();
    this.saving.set(true);
    (type ? this.service.update(this.owner(), type.key, definition) : this.service.create(this.owner(), definition)).subscribe({
      next: (types) => {
        this.saving.set(false);
        this.toast.show(t(type ? 'issueTypes.updated' : 'issueTypes.created'));
        this.saved.emit(types);
      },
      error: () => {
        this.saving.set(false);
        this.toast.show(t('issueTypes.saveFailed'), 'error');
      },
    });
  }
}
