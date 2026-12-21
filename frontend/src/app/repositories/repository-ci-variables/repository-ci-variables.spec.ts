import { TestBed } from '@angular/core/testing';
import { By } from '@angular/platform-browser';
import { GbtInput } from '@masmarino/gabarit/input';
import { of, Subject, throwError } from 'rxjs';
import { RepositoryCiVariables } from './repository-ci-variables';
import { CiVariableSummary, ProtectedBranchRule, RepositorySettingsService } from '../repository-settings.service';
import { createSettingsSection } from '../settings-section-testing';

describe('RepositoryCiVariables', () => {
  function setup() {
    const repositorySettingsStub = {
      listProtectedBranches: vi.fn(() => of<ProtectedBranchRule[]>([{ id: 'p1', pattern: 'main', requiredApprovals: 0, requiredChecks: [], createdAt: '2026-01-01T00:00:00Z' }])),
      listCiVariables: vi.fn(() => of<CiVariableSummary[]>([])),
      setCiVariable: vi.fn(() => of<CiVariableSummary>({ id: 'v1', key: 'KEY', masked: true, protected: true })),
      setCiVariableProtection: vi.fn((_repo: string, id: string, isProtected: boolean) => of<CiVariableSummary>({ id, key: 'RUST_LOG', masked: false, protected: isProtected })),
      deleteCiVariable: vi.fn(() => of<void>(undefined)),
    };
    return { ...createSettingsSection(RepositoryCiVariables, [{ provide: RepositorySettingsService, useValue: repositorySettingsStub }]), repositorySettingsStub };
  }

  it('lists configured CI variables, masking their value', () => {
    const { fixture, repositorySettingsStub } = setup();
    repositorySettingsStub.listCiVariables.mockReturnValue(of([{ id: 'v1', key: 'API_KEY', masked: true, protected: true }]));
    fixture.detectChanges();

    expect(fixture.nativeElement.textContent).toContain('API_KEY');
    expect(fixture.nativeElement.textContent).toContain('••••••••');
  });

  it('sets the variable name in monospace (an identifier), not the value', () => {
    const { fixture } = setup();
    fixture.detectChanges();

    const [name, value] = fixture.debugElement.queryAll(By.directive(GbtInput)).map((d) => d.componentInstance as GbtInput);
    expect(name.label()).toBe('Nom');
    expect(name.mono()).toBe(true);
    expect(value.label()).toBe('Valeur');
    expect(value.mono()).toBe(false);
  });

  it('surfaces an error when loading CI variables fails', () => {
    const { fixture, repositorySettingsStub, toastStub } = setup();
    repositorySettingsStub.listCiVariables.mockReturnValue(throwError(() => ({ status: 500 })));
    fixture.detectChanges();

    expect(toastStub.show).toHaveBeenCalledWith('Impossible de charger les réglages. Réessayez plus tard.', 'error');
  });

  it('adds a variable with the given key and value, and clears the form', () => {
    const { component, repositorySettingsStub } = setup();

    component['newVariableKey'].set('API_KEY');
    component['newVariableValue'].set('secret');
    component.addVariable();

    expect(repositorySettingsStub.setCiVariable).toHaveBeenCalledWith('repo-1', 'API_KEY', 'secret', true, true);
    expect(component['newVariableKey']()).toBe('');
    expect(component['newVariableValue']()).toBe('');
    // ngOnInit never ran here, so this is the one refetch.
    expect(repositorySettingsStub.listCiVariables).toHaveBeenCalledTimes(1);
  });

  it('does not add a variable when the key or value is missing', () => {
    const { component, repositorySettingsStub } = setup();

    component['newVariableKey'].set('');
    component['newVariableValue'].set('secret');
    component.addVariable();

    expect(repositorySettingsStub.setCiVariable).not.toHaveBeenCalled();
  });

  it('refuses a name an environment variable cannot have, and says so', () => {
    const { component, fixture, repositorySettingsStub } = setup();
    fixture.detectChanges();

    component['newVariableKey'].set('1-BAD');
    component['newVariableValue'].set('secret');
    fixture.detectChanges();
    component.addVariable();

    expect(component['keyProblem']()).toContain('sans commencer par un chiffre');
    expect(repositorySettingsStub.setCiVariable).not.toHaveBeenCalled();
  });

  it('tells its host when a variable was added or deleted, so that what depends on the list can be refreshed', () => {
    const { component, fixture } = setup();
    fixture.detectChanges();
    const changed = vi.fn();
    component.changed.subscribe(changed);

    component['newVariableKey'].set('API_KEY');
    component['newVariableValue'].set('secret');
    component.addVariable();
    component['deleteVariable']('v1');

    expect(changed).toHaveBeenCalledTimes(2);
  });

  it('starts the form with the name its host suggests', () => {
    const { fixture, component } = setup();
    fixture.componentRef.setInput('prefillKey', 'DEPLOY_TOKEN');
    fixture.detectChanges();

    expect(component['newVariableKey']()).toBe('DEPLOY_TOKEN');
  });

  describe('layout', () => {
    const VARIABLES: CiVariableSummary[] = [
      { id: 'v1', key: 'DATABASE_URL', masked: true, protected: true },
      { id: 'v2', key: 'RUST_LOG', masked: false, protected: false },
    ];
    const text = (el: Element | null | undefined) => el?.textContent?.replace(/\s+/g, ' ').trim();
    const button = (root: Element, label: string) =>
      Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find((b) => b.textContent?.trim() === label || b.getAttribute('aria-label') === label);

    function loaded(variables: CiVariableSummary[] = VARIABLES) {
      const ctx = setup();
      ctx.repositorySettingsStub.listCiVariables.mockReturnValue(of(variables));
      ctx.fixture.detectChanges();
      return { ...ctx, el: ctx.fixture.nativeElement as HTMLElement };
    }

    it('has a creation card and a list card with the number of variables', () => {
      const { el } = loaded();

      const headings = Array.from(el.querySelectorAll('gbt-card h2')).map(text);
      expect(headings).toEqual(['Ajouter une variable', 'Variables 2']);
      expect(el.querySelectorAll('gbt-card .gbt-card__description')).toHaveLength(2);
    });

    it('lists each variable as a row: its key, then whether its value is masked in the job logs (text, not colour alone)', () => {
      const { el } = loaded();

      const rows = Array.from(el.querySelectorAll('ul > li > gbt-list-row'));
      expect(rows.map((row) => text(row.querySelector('.repository-ci-variables__key')))).toEqual(['DATABASE_URL', 'RUST_LOG']);
      expect(text(rows[0].querySelector('.repository-ci-variables__value'))).toContain('Masquée');
      expect(text(rows[1].querySelector('.repository-ci-variables__value'))).toContain('Visible dans les journaux');
    });

    it('says of each variable whether every branch gets it, in words', () => {
      const { el } = loaded();

      expect(Array.from(el.querySelectorAll('.repository-ci-variables__reach')).map(text)).toEqual(['Branches protégées', 'Toutes les branches']);
    });

    it('changes the protection of a variable without its value, then reads the list again', () => {
      const { fixture, el, repositorySettingsStub, toastStub } = loaded();

      button(el, 'Donner DATABASE_URL à toutes les branches')!.click();
      expect(repositorySettingsStub.setCiVariableProtection).toHaveBeenCalledWith('repo-1', 'v1', false);
      fixture.detectChanges();

      button(el, 'Réserver RUST_LOG aux branches protégées')!.click();
      expect(repositorySettingsStub.setCiVariableProtection).toHaveBeenLastCalledWith('repo-1', 'v2', true);
      expect(toastStub.show).toHaveBeenLastCalledWith('« RUST_LOG » est réservée aux branches protégées.');
      expect(repositorySettingsStub.listCiVariables).toHaveBeenCalledTimes(3);
    });

    it('sends one change of protection at a time, and says when it failed', () => {
      const { fixture, el, repositorySettingsStub, toastStub } = loaded();
      const pending = new Subject<CiVariableSummary>();
      repositorySettingsStub.setCiVariableProtection.mockReturnValue(pending);

      const toggle = button(el, 'Donner DATABASE_URL à toutes les branches')!;
      toggle.click();
      toggle.click();
      expect(repositorySettingsStub.setCiVariableProtection).toHaveBeenCalledTimes(1);

      pending.error({ status: 500 });
      fixture.detectChanges();
      expect(toastStub.show).toHaveBeenCalledWith('Impossible de modifier la protection de la variable.', 'error');
      expect(button(el, 'Donner DATABASE_URL à toutes les branches')!.disabled).toBe(false);
    });

    it('protects a new variable unless told otherwise', () => {
      const { component, repositorySettingsStub } = loaded();
      component['newVariableKey'].set('TEST_URL');
      component['newVariableValue'].set('http://test');
      component['newVariableProtected'].set(false);

      component.addVariable();

      expect(repositorySettingsStub.setCiVariable).toHaveBeenCalledWith('repo-1', 'TEST_URL', 'http://test', true, false);
      expect(component['newVariableProtected']()).toBe(true);
    });

    it('warns that protected variables reach no branch when the repository protects none', () => {
      const warning = (el: Element) => text(el.querySelector('.repository-ci-variables__out-of-reach'));
      expect(warning(loaded().el)).toBeUndefined();
      TestBed.resetTestingModule();

      const { fixture, repositorySettingsStub } = setup();
      repositorySettingsStub.listProtectedBranches.mockReturnValue(of([]));
      repositorySettingsStub.listCiVariables.mockReturnValue(of(VARIABLES));
      fixture.detectChanges();
      expect(warning(fixture.nativeElement)).toContain('Ce dépôt ne protège aucune branche');
    });

    it('shows skeleton rows while the variables load', () => {
      const { fixture, repositorySettingsStub } = setup();
      repositorySettingsStub.listCiVariables.mockReturnValue(new Subject<CiVariableSummary[]>());
      fixture.detectChanges();
      const el = fixture.nativeElement as HTMLElement;

      expect(el.querySelectorAll('gbt-skeleton-list .gbt-skeleton-list__row')).toHaveLength(3);
      // One polite status, outside any aria-busy region (those can hold back the announcement).
      expect(text(el.querySelector('gbt-skeleton-list [role="status"]'))).toBe('Chargement des variables…');
      expect(el.querySelector('[aria-busy="true"]')).toBeNull();
      expect(el.querySelector('gbt-list-row')).toBeNull();
      expect(text(el.querySelector('gbt-empty-state'))).toBeUndefined();
    });

    it('explains the empty list', () => {
      const { el } = loaded([]);

      expect(el.querySelector('gbt-list-row')).toBeNull();
      expect(text(el.querySelector('gbt-empty-state'))).toContain('Aucune variable définie');
      expect(text(el.querySelector('gbt-card:last-of-type h2'))).toBe('Variables 0');
    });

    it('shows a failed state with a retry button when the list cannot be loaded', () => {
      const { fixture, repositorySettingsStub } = setup();
      repositorySettingsStub.listCiVariables.mockReturnValue(throwError(() => ({ status: 500 })));
      fixture.detectChanges();
      const el = fixture.nativeElement as HTMLElement;
      const failed = el.querySelector('gbt-alert .gbt-alert');
      expect(text(failed)).toContain("Les variables n'ont pas pu être chargées");
      expect(failed?.getAttribute('data-variant')).toBe('error');
      // The toast announces the failure, so the inline block stays silent.
      expect(failed?.getAttribute('role')).toBeNull();
      expect(failed?.getAttribute('aria-live')).toBeNull();
      expect(failed?.querySelector('button')?.textContent?.trim()).toBe('Réessayer');
      expect(el.querySelectorAll('[role="alert"], [aria-live]')).toHaveLength(0);

      repositorySettingsStub.listCiVariables.mockReturnValue(of(VARIABLES));
      button(el, 'Réessayer')!.click();
      fixture.detectChanges();
      expect(el.querySelectorAll('gbt-list-row')).toHaveLength(2);
    });

    it('adds the variable when the form is submitted (Enter in a field)', () => {
      const { component, el, repositorySettingsStub } = loaded();
      component['newVariableKey'].set('API_KEY');
      component['newVariableValue'].set('secret');

      el.querySelector('form')!.dispatchEvent(new Event('submit', { cancelable: true }));

      expect(repositorySettingsStub.setCiVariable).toHaveBeenCalledWith('repo-1', 'API_KEY', 'secret', true, true);
    });

    const dialog = (el: HTMLElement) => el.querySelector<HTMLElement>('gbt-confirm-danger-modal [role="dialog"]');

    it('confirms before deleting, without making the user retype the name: confirming deletes that variable and drops its row', () => {
      const { fixture, el, repositorySettingsStub, toastStub } = loaded();

      expect(dialog(el)).toBeNull();
      button(el.querySelectorAll('gbt-list-row')[1], 'Supprimer la variable RUST_LOG')!.click();
      fixture.detectChanges();

      const modal = dialog(el)!;
      expect(modal.getAttribute('aria-label')).toBe('Supprimer la variable');
      expect(text(modal)).toContain('RUST_LOG');
      expect(modal.querySelector('input')).toBeNull();
      expect(button(modal, 'Supprimer')!.disabled).toBe(false);
      expect(repositorySettingsStub.deleteCiVariable).not.toHaveBeenCalled();

      repositorySettingsStub.listCiVariables.mockReturnValue(of([VARIABLES[0]]));
      button(modal, 'Supprimer')!.click();
      fixture.detectChanges();

      expect(repositorySettingsStub.deleteCiVariable).toHaveBeenCalledExactlyOnceWith('repo-1', 'v2');
      expect(dialog(el)).toBeNull();
      expect(Array.from(el.querySelectorAll('.repository-ci-variables__key')).map(text)).toEqual(['DATABASE_URL']);
      expect(toastStub.show).toHaveBeenCalledWith('Variable supprimée.');
    });

    it('keeps the confirmation open and busy while the deletion runs: a second click sends nothing', () => {
      const { fixture, el, repositorySettingsStub } = loaded();
      const pending = new Subject<void>();
      repositorySettingsStub.deleteCiVariable.mockReturnValue(pending);

      button(el.querySelectorAll('gbt-list-row')[0], 'Supprimer la variable DATABASE_URL')!.click();
      fixture.detectChanges();
      button(dialog(el)!, 'Supprimer')!.click();
      fixture.detectChanges();

      expect(dialog(el)!.querySelector('.gbt-button--danger')!.getAttribute('aria-busy')).toBe('true');
      dialog(el)!.querySelector<HTMLButtonElement>('.gbt-button--danger')!.click();
      button(dialog(el)!, 'Annuler')!.click();
      fixture.detectChanges();
      expect(repositorySettingsStub.deleteCiVariable).toHaveBeenCalledTimes(1);
      expect(dialog(el)).not.toBeNull();

      pending.next();
      pending.complete();
      fixture.detectChanges();
      expect(dialog(el)).toBeNull();
    });

    it('closes the confirmation and says so when deleting fails, keeping the row', () => {
      const { fixture, el, repositorySettingsStub, toastStub } = loaded();
      repositorySettingsStub.deleteCiVariable.mockReturnValue(throwError(() => ({ status: 500 })));

      button(el.querySelectorAll('gbt-list-row')[0], 'Supprimer la variable DATABASE_URL')!.click();
      fixture.detectChanges();
      button(dialog(el)!, 'Supprimer')!.click();
      fixture.detectChanges();

      expect(repositorySettingsStub.deleteCiVariable).toHaveBeenCalledWith('repo-1', 'v1');
      expect(dialog(el)).toBeNull();
      expect(toastStub.show).toHaveBeenCalledWith('Impossible de supprimer la variable.', 'error');
      expect(el.querySelectorAll('gbt-list-row')).toHaveLength(2);
    });
  });
});
