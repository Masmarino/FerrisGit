import { CdkDrag, CdkDragDrop, CdkDropList, moveItemInArray } from '@angular/cdk/drag-drop';
import { Component, computed, inject, input, OnInit, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslocoPipe } from '@jsverse/transloco';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Card } from '@masmarino/gabarit/card';
import { ListRow } from '@masmarino/gabarit/list-row';
import { Menu, MenuItem } from '@masmarino/gabarit/menu';
import { Modal } from '@masmarino/gabarit/modal';
import { Select } from '@masmarino/gabarit/select';
import { SkeletonList } from '@masmarino/gabarit/skeleton-list';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { Observable } from 'rxjs';
import { t } from '../../../shared/i18n/translator';
import { TranslocoCountPipe } from '../../../shared/i18n/transloco-count.pipe';
import { issueTypeOptions, issueTypePresentation } from '../../issue-kind';
import { IssueTypeBadge } from '../issue-type-badge/issue-type-badge';
import { IssueTypeFormModal } from '../issue-type-form-modal/issue-type-form-modal';
import { ISSUE_LEVELS, IssueLevel, IssueType, IssueTypeOwner, IssueTypeScheme, IssueTypesService } from '../issue-types.service';

const LEVEL_TEXTS: Record<IssueLevel, { name: () => string; help: () => string }> = {
  epic: { name: () => t('issueTypes.levels.epic'), help: () => t('issueTypes.levels.epicHelp') },
  standard: { name: () => t('issueTypes.levels.standard'), help: () => t('issueTypes.levels.standardHelp') },
  subtask: { name: () => t('issueTypes.levels.subtask'), help: () => t('issueTypes.levels.subtaskHelp') },
};

/** The issue types of a repository or a group: their order, those offered, the default one, and their definitions. */
@Component({
  selector: 'fg-issue-types-settings',
  standalone: true,
  imports: [
    TranslocoPipe,
    TranslocoCountPipe,
    FormsModule,
    CdkDrag,
    CdkDropList,
    Alert,
    Badge,
    Button,
    Card,
    IssueTypeBadge,
    IssueTypeFormModal,
    ListRow,
    Menu,
    MenuItem,
    Modal,
    Select,
    SkeletonList,
  ],
  templateUrl: './issue-types-settings.html',
  styleUrl: './issue-types-settings.scss',
})
export class IssueTypesSettings implements OnInit {
  owner = input.required<IssueTypeOwner>();

  private service = inject(IssueTypesService);
  private toast = inject(GbtToastService);

  protected types = signal<IssueType[] | null>(null);
  protected failed = signal(false);
  /** One change at a time: each one sends the whole order. */
  protected saving = signal(false);

  protected creating = signal(false);
  protected edited = signal<IssueType | null>(null);
  protected pendingDelete = signal<IssueType | null>(null);
  protected replacement = signal<string | null>(null);

  protected levels = computed(() =>
    ISSUE_LEVELS.map((level) => ({
      level,
      name: LEVEL_TEXTS[level].name(),
      help: LEVEL_TEXTS[level].help(),
      types: (this.types() ?? []).filter((type) => type.level === level),
    })),
  );
  /** Its issues take another type. A redefined one gives them the inherited type back. */
  protected needsReplacement = computed(() => {
    const type = this.pendingDelete();
    return type !== null && !type.redefines && type.issueCount > 0;
  });
  protected replacements = computed(() => {
    const type = this.pendingDelete();
    return issueTypeOptions((this.types() ?? []).filter((other) => type && other.level === type.level && other.key !== type.key));
  });

  ngOnInit(): void {
    this.load();
  }

  protected load(): void {
    this.failed.set(false);
    this.service.list(this.owner()).subscribe({
      next: (types) => this.types.set(types),
      error: () => this.failed.set(true),
    });
  }

  protected nameOf(type: IssueType): string {
    return issueTypePresentation(type).label;
  }

  protected originOf(type: IssueType): string | null {
    if (type.own) {
      return type.redefines ? t('issueTypes.customized') : null;
    }
    return type.origin === 'group' ? t('issueTypes.fromGroup') : t('issueTypes.builtIn');
  }

  protected drop(event: CdkDragDrop<unknown>, level: IssueLevel): void {
    this.move(level, event.previousIndex, event.currentIndex);
  }

  protected move(level: IssueLevel, from: number, to: number): void {
    const types = this.types() ?? [];
    const moved = types.filter((type) => type.level === level);
    if (from === to || to < 0 || to >= moved.length) {
      return;
    }
    moveItemInArray(moved, from, to);
    // The other levels keep their places.
    this.saveScheme(types.map((type) => (type.level === level ? moved.shift()! : type)));
  }

  protected setEnabled(changed: IssueType, enabled: boolean): void {
    this.saveScheme((this.types() ?? []).map((type) => (type === changed ? { ...type, enabled } : type)));
  }

  protected makeDefault(changed: IssueType): void {
    this.saveScheme((this.types() ?? []).map((type) => ({ ...type, isDefault: type === changed })));
  }

  protected resetScheme(): void {
    this.apply(this.service.resetScheme(this.owner()), t('issueTypes.schemeReset'));
  }

  /** Shown at once, and put back if the server refuses. */
  private saveScheme(next: IssueType[]): void {
    const before = this.types();
    const scheme: IssueTypeScheme = {
      order: next.map((type) => type.key),
      disabled: next.filter((type) => !type.enabled).map((type) => type.key),
      defaultKey: next.find((type) => type.isDefault)?.key ?? null,
    };
    this.types.set(next);
    this.apply(this.service.setScheme(this.owner(), scheme), t('issueTypes.schemeSaved'), () => this.types.set(before));
  }

  private apply(request: Observable<IssueType[]>, done: string, undo: () => void = () => undefined): void {
    this.saving.set(true);
    request.subscribe({
      next: (types) => {
        this.saving.set(false);
        this.types.set(types);
        this.toast.show(done);
      },
      error: () => {
        this.saving.set(false);
        undo();
        this.toast.show(t('issueTypes.saveFailed'), 'error');
      },
    });
  }

  protected closeForm(): void {
    this.creating.set(false);
    this.edited.set(null);
  }

  protected onSaved(types: IssueType[]): void {
    this.closeForm();
    this.types.set(types);
  }

  protected askDelete(type: IssueType): void {
    this.replacement.set(null);
    this.pendingDelete.set(type);
  }

  protected confirmDelete(): void {
    const type = this.pendingDelete();
    if (!type || (this.needsReplacement() && !this.replacement())) {
      return;
    }
    const replacement = this.needsReplacement() ? this.replacement() : null;
    this.pendingDelete.set(null);
    this.apply(this.service.delete(this.owner(), type.key, replacement), type.redefines ? t('issueTypes.restored') : t('issueTypes.deleted'));
  }
}
