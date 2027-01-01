import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { CdkDropList } from '@angular/cdk/drag-drop';
import { By } from '@angular/platform-browser';
import { GbtToastService } from '@masmarino/gabarit/toaster';
import { BUILT_IN_TYPES, INCIDENT, issueType } from '../../issue-type-fixtures';
import { IssueType, IssueTypeOwner } from '../issue-types.service';
import { IssueTypesSettings } from './issue-types-settings';

const TYPES_URL = '/api/repositories/repo-1/issue-types';
const SCHEME_URL = '/api/repositories/repo-1/issue-type-scheme';
const OWN_BUG = issueType('bug', { name: 'Défaut', redefines: true });

describe('IssueTypesSettings', () => {
  function setup(owner: IssueTypeOwner = { kind: 'repository', id: 'repo-1' }) {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting()] });
    const fixture = TestBed.createComponent(IssueTypesSettings);
    fixture.componentRef.setInput('owner', owner);
    fixture.detectChanges();
    return { fixture, http: TestBed.inject(HttpTestingController), el: fixture.nativeElement as HTMLElement };
  }

  function loaded(types: IssueType[] = [...BUILT_IN_TYPES, INCIDENT]) {
    const ctx = setup();
    ctx.http.expectOne(TYPES_URL).flush(types);
    ctx.fixture.detectChanges();
    return ctx;
  }

  const text = (el: Element | null | undefined) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
  const sections = (el: HTMLElement) => Array.from(el.querySelectorAll<HTMLElement>('.issue-types__level'));
  const names = (section: HTMLElement) => Array.from(section.querySelectorAll('fg-issue-type-badge'), text);
  const row = (el: HTMLElement, name: string) => Array.from(el.querySelectorAll<HTMLElement>('.issue-types__row')).find((li) => text(li.querySelector('fg-issue-type-badge')) === name)!;
  const button = (root: ParentNode, label: string) => Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find((b) => text(b) === label || b.getAttribute('aria-label') === label);
  const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]')!;
  const lastToast = () => TestBed.inject(GbtToastService).toasts().at(-1);

  function actions({ fixture, el }: ReturnType<typeof setup>, name: string): HTMLButtonElement[] {
    button(row(el, name), `Actions du type ${name}`)!.click();
    fixture.detectChanges();
    return Array.from(document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'));
  }

  function choose(ctx: ReturnType<typeof setup>, name: string, action: string): void {
    actions(ctx, name)
      .find((item) => text(item) === action)!
      .click();
    ctx.fixture.detectChanges();
  }

  it('groups the types by level, and says where each one comes from', () => {
    const { el } = loaded([OWN_BUG, ...BUILT_IN_TYPES.slice(1), INCIDENT, issueType('shared', { name: 'Partagé', own: false, origin: 'group' })]);

    expect(sections(el).map(names)).toEqual([['Epic'], ['Défaut', 'Fonctionnalité', 'Tâche', 'Incident', 'Partagé'], ['Sous-tâche']]);
    expect(text(row(el, 'Défaut'))).toContain('Personnalisé ici');
    expect(text(row(el, 'Tâche'))).toContain('Fourni par FerrisGit');
    expect(text(row(el, 'Tâche'))).toContain('Par défaut');
    expect(text(row(el, 'Partagé'))).toContain("Hérité d'un groupe");
    expect(text(row(el, 'Incident'))).toContain('5 champs');
  });

  it('tries again when the types cannot be read', () => {
    const { fixture, http, el } = setup();
    http.expectOne(TYPES_URL).flush('boom', { status: 500, statusText: 'Server Error' });
    fixture.detectChanges();
    expect(text(el.querySelector('gbt-alert'))).toContain('Impossible de charger les types.');

    button(el, 'Réessayer')!.click();
    http.expectOne(TYPES_URL).flush(BUILT_IN_TYPES);
    fixture.detectChanges();
    expect(sections(el)).toHaveLength(3);
  });

  it('reorders a level by dragging, leaving the others where they are', () => {
    const { fixture, http, el } = loaded();
    const list = fixture.debugElement.queryAll(By.directive(CdkDropList))[1].injector.get(CdkDropList);
    list.dropped.emit({ previousIndex: 3, currentIndex: 0 } as never);
    fixture.detectChanges();
    expect(names(sections(el)[1])).toEqual(['Incident', 'Bug', 'Fonctionnalité', 'Tâche']);

    const request = http.expectOne({ url: SCHEME_URL, method: 'PUT' });
    expect(request.request.body).toEqual({ order: ['incident', 'bug', 'feature', 'epic', 'subtask', 'task'], disabled: [], defaultKey: 'task' });
  });

  it('puts the order back when the server refuses it', () => {
    const ctx = loaded();
    choose(ctx, 'Bug', 'Descendre');
    expect(names(sections(ctx.el)[1]).slice(0, 2)).toEqual(['Fonctionnalité', 'Bug']);
    ctx.http.expectOne(SCHEME_URL).flush('boom', { status: 500, statusText: 'Server Error' });
    ctx.fixture.detectChanges();

    expect(names(sections(ctx.el)[1]).slice(0, 2)).toEqual(['Bug', 'Fonctionnalité']);
    expect(lastToast()).toMatchObject({ variant: 'error' });
  });

  it('turns a type off, and chooses the default one', () => {
    const ctx = loaded();
    choose(ctx, 'Fonctionnalité', 'Désactiver');
    const off = ctx.http.expectOne(SCHEME_URL);
    expect(off.request.body).toMatchObject({ disabled: ['feature'], defaultKey: 'task' });
    off.flush(BUILT_IN_TYPES);
    ctx.fixture.detectChanges();

    choose(ctx, 'Bug', 'Choisir par défaut');
    expect(ctx.http.expectOne(SCHEME_URL).request.body).toMatchObject({ disabled: [], defaultKey: 'bug' });
  });

  it('never turns the default type off, nor deletes an inherited one', () => {
    const ctx = loaded();
    expect(actions(ctx, 'Tâche').map(text)).toEqual(['Monter', 'Descendre']);
  });

  it('goes back to the inherited settings', () => {
    const { http, el } = loaded();
    button(el, 'Rétablir les réglages hérités')!.click();
    http.expectOne({ url: SCHEME_URL, method: 'DELETE' }).flush(BUILT_IN_TYPES);
    expect(lastToast()).toMatchObject({ message: 'Réglages hérités rétablis.' });
  });

  it('asks which type the issues take before deleting theirs', () => {
    const ctx = loaded();
    choose(ctx, 'Incident', 'Supprimer');
    expect(text(dialog())).toContain('3 tickets ont ce type.');
    const confirm = button(dialog(), 'Supprimer')!;
    expect(confirm.disabled).toBe(true);

    dialog().querySelector<HTMLButtonElement>('.gbt-select__trigger')!.click();
    ctx.fixture.detectChanges();
    const options = Array.from(document.querySelectorAll<HTMLElement>('.gbt-select__option'));
    expect(options.map(text)).toEqual(['Bug', 'Fonctionnalité', 'Tâche']);
    options[0].click();
    ctx.fixture.detectChanges();
    confirm.click();
    ctx.http.expectOne({ url: `${TYPES_URL}/incident?replacement=bug`, method: 'DELETE' }).flush(BUILT_IN_TYPES);
    ctx.fixture.detectChanges();
    expect(row(ctx.el, 'Incident')).toBeUndefined();
  });

  it('brings the original type back without asking for another', () => {
    const ctx = loaded([{ ...OWN_BUG, issueCount: 2 }, ...BUILT_IN_TYPES.slice(1)]);
    choose(ctx, 'Défaut', "Revenir au type d'origine");
    button(dialog(), "Revenir au type d'origine")!.click();
    ctx.http.expectOne({ url: `${TYPES_URL}/bug`, method: 'DELETE' }).flush(BUILT_IN_TYPES);
    expect(lastToast()).toMatchObject({ message: "Type d'origine rétabli." });
  });

  describe('form', () => {
    function type({ fixture }: ReturnType<typeof setup>, field: HTMLInputElement | HTMLTextAreaElement, value: string): void {
      field.value = value;
      field.dispatchEvent(new Event('input'));
      fixture.detectChanges();
    }

    async function open(ctx: ReturnType<typeof setup>, label: string): Promise<void> {
      button(ctx.el, label)!.click();
      ctx.fixture.detectChanges();
      await ctx.fixture.whenStable();
      ctx.fixture.detectChanges();
    }

    it('creates a type with a field, in a group too', async () => {
      const ctx = setup({ kind: 'group', id: 'g1' });
      ctx.http.expectOne('/api/groups/g1/issue-types').flush(BUILT_IN_TYPES);
      ctx.fixture.detectChanges();
      await open(ctx, 'Nouveau type');
      const submit = () => button(dialog(), 'Créer le type')!;
      expect(submit().disabled).toBe(true);

      type(ctx, dialog().querySelector<HTMLInputElement>('.type-form__row input')!, ' Incident ');
      const icon = dialog().querySelector<HTMLInputElement>('input[value="flag"]')!;
      icon.click();
      button(dialog(), 'Ajouter un champ')!.click();
      ctx.fixture.detectChanges();
      await ctx.fixture.whenStable();
      expect(submit().disabled).toBe(true);
      type(ctx, dialog().querySelector<HTMLInputElement>('.type-fields__main input')!, 'Gravité');
      dialog().querySelector<HTMLButtonElement>('.type-fields__kind .gbt-select__trigger')!.click();
      ctx.fixture.detectChanges();
      Array.from(document.querySelectorAll<HTMLElement>('.gbt-select__option'))
        .find((option) => text(option) === 'Liste de choix')!
        .click();
      ctx.fixture.detectChanges();
      expect(submit().disabled).toBe(true);
      type(ctx, dialog().querySelector<HTMLTextAreaElement>('.type-fields textarea')!, 'Basse\n\n Haute ');
      submit().click();

      const request = ctx.http.expectOne({ url: '/api/groups/g1/issue-types', method: 'POST' });
      expect(request.request.body).toMatchObject({
        name: 'Incident',
        icon: 'flag',
        level: 'standard',
        template: '',
        fields: [{ key: '', name: 'Gravité', kind: 'select', required: false, options: ['Basse', 'Haute'] }],
      });
      request.flush([...BUILT_IN_TYPES, INCIDENT]);
      ctx.fixture.detectChanges();
      expect(dialog()).toBeNull();
      expect(row(ctx.el, 'Incident')).toBeDefined();
    });

    it('customizes an inherited type under its key, its level kept', async () => {
      const ctx = loaded();
      await open(ctx, 'Personnaliser le type Bug');
      expect(text(dialog().querySelector('.gbt-modal__title'))).toBe('Personnaliser le type');
      expect(dialog().querySelector<HTMLButtonElement>('.type-form__level .gbt-select__trigger')!.disabled).toBe(true);
      type(ctx, dialog().querySelector<HTMLInputElement>('.type-form__row input')!, 'Défaut');
      button(dialog(), 'Enregistrer')!.click();
      expect(ctx.http.expectOne({ url: `${TYPES_URL}/bug`, method: 'PUT' }).request.body).toMatchObject({ name: 'Défaut', level: 'standard' });
    });

    it('keeps the keys of the fields it reorders, and the dialog when it cannot save', async () => {
      const ctx = loaded();
      await open(ctx, 'Modifier le type Incident');
      dialog().querySelectorAll<HTMLButtonElement>('button[aria-label="Descendre"]')[0].click();
      ctx.fixture.detectChanges();
      button(dialog(), 'Supprimer Annoncé')!.click();
      ctx.fixture.detectChanges();
      button(dialog(), 'Enregistrer')!.click();
      const request = ctx.http.expectOne({ url: `${TYPES_URL}/incident`, method: 'PUT' });
      expect(request.request.body.fields.map((field: { key: string }) => field.key)).toEqual(['users', 'severity', 'seen-on', 'report']);
      request.flush('taken', { status: 409, statusText: 'Conflict' });
      ctx.fixture.detectChanges();
      expect(dialog()).not.toBeNull();
      expect(lastToast()).toMatchObject({ variant: 'error' });
    });
  });
});
