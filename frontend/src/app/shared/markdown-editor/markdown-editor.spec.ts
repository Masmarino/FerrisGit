import { ComponentFixture, TestBed } from '@angular/core/testing';
import type { Editor } from '@tiptap/core';
import { MarkdownEditor } from './markdown-editor';

describe('MarkdownEditor', () => {
  async function open(markdown = ''): Promise<ComponentFixture<MarkdownEditor>> {
    const fixture = TestBed.createComponent(MarkdownEditor);
    fixture.componentRef.setInput('label', 'Description');
    fixture.componentRef.setInput('placeholder', 'Contexte');
    fixture.componentRef.setInput('markdown', markdown);
    document.body.appendChild(fixture.nativeElement);
    fixture.detectChanges();
    await fixture.whenStable();
    fixture.detectChanges();
    return fixture;
  }

  const root = (fixture: ComponentFixture<MarkdownEditor>) => fixture.nativeElement as HTMLElement;
  const editor = (fixture: ComponentFixture<MarkdownEditor>) => (root(fixture).querySelector('.ProseMirror') as unknown as { editor: Editor }).editor;
  const tool = (fixture: ComponentFixture<MarkdownEditor>, name: string) => root(fixture).querySelector<HTMLButtonElement>(`.markdown-editor__tool[aria-label="${name}"]`)!;
  const button = (fixture: ComponentFixture<MarkdownEditor>, text: string) => Array.from(root(fixture).querySelectorAll('button')).find((found) => found.textContent?.trim() === text);
  const markdown = (fixture: ComponentFixture<MarkdownEditor>) => fixture.componentInstance.markdown();

  function press(fixture: ComponentFixture<MarkdownEditor>, name: string): void {
    tool(fixture, name).click();
    fixture.detectChanges();
  }

  function writeAddress(fixture: ComponentFixture<MarkdownEditor>, address: string, key = 'Enter'): void {
    const field = root(fixture).querySelector<HTMLInputElement>('.markdown-editor__address input')!;
    field.value = address;
    field.dispatchEvent(new Event('input'));
    field.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    fixture.detectChanges();
  }

  it.each([
    ['Titre 1', '# mot'],
    ['Titre 2', '## mot'],
    ['Titre 3', '### mot'],
    ['Gras', '**mot**'],
    ['Italique', '*mot*'],
    ['Barré', '~~mot~~'],
    ['Code', '`mot`'],
    ['Liste à puces', '- mot'],
    ['Liste numérotée', '1. mot'],
    ['Liste de tâches', '- [ ] mot'],
    ['Citation', '> mot'],
    ['Bloc de code', '```\nmot\n```'],
  ])('formats the text with "%s", and back', async (name, expected) => {
    const fixture = await open('mot');
    editor(fixture).commands.setTextSelection({ from: 1, to: 4 });

    press(fixture, name);
    expect(markdown(fixture)).toBe(expected);
    expect(tool(fixture, name).getAttribute('aria-pressed')).toBe('true');
    press(fixture, name);
    expect(markdown(fixture)).toBe('mot');
    expect(tool(fixture, name).getAttribute('aria-pressed')).toBe('false');
  });

  it('undoes and redoes, once there is something to', async () => {
    const fixture = await open('mot');
    expect(tool(fixture, 'Annuler la dernière modification').getAttribute('aria-disabled')).toBe('true');
    editor(fixture).commands.selectAll();
    press(fixture, 'Gras');

    press(fixture, 'Annuler la dernière modification');
    expect(markdown(fixture)).toBe('mot');
    press(fixture, 'Rétablir');
    expect(markdown(fixture)).toBe('**mot**');
  });

  it('links the selection, completes the address, and removes the link', async () => {
    const fixture = await open('mot');
    editor(fixture).commands.selectAll();
    press(fixture, 'Lien');
    writeAddress(fixture, 'example.org/a');
    expect(markdown(fixture)).toBe('[mot](https://example.org/a)');
    expect(root(fixture).querySelector('.markdown-editor__link')).toBeNull();

    press(fixture, 'Lien');
    button(fixture, 'Retirer le lien')!.click();
    expect(markdown(fixture)).toBe('mot');
  });

  it('writes the address itself when nothing is selected, and refuses a dangerous one', async () => {
    const fixture = await open();
    press(fixture, 'Lien');
    writeAddress(fixture, 'https://example.org');
    expect(markdown(fixture)).toBe('<https://example.org>');

    const other = await open('mot');
    editor(other).commands.selectAll();
    press(other, 'Lien');
    writeAddress(other, 'javascript:alert(1)');
    expect(markdown(other)).toBe('mot');
  });

  it('closes the address alone with Escape, not the dialog around it', async () => {
    const fixture = await open('mot');
    const escaped = vi.fn();
    document.addEventListener('keydown', escaped);
    press(fixture, 'Lien');
    writeAddress(fixture, 'https://example.org', 'Escape');
    document.removeEventListener('keydown', escaped);

    expect(root(fixture).querySelector('.markdown-editor__link')).toBeNull();
    expect(escaped).not.toHaveBeenCalled();
    expect(markdown(fixture)).toBe('mot');
  });

  it('is one stop for the Tab key, then moves with the arrows', async () => {
    const fixture = await open();
    const tools = Array.from(root(fixture).querySelectorAll<HTMLButtonElement>('.markdown-editor__tool'));
    const go = (key: string) => {
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
      fixture.detectChanges();
      return [document.activeElement!.getAttribute('aria-label'), tools.filter((found) => found.tabIndex === 0).length];
    };
    tools[0].focus();

    expect(go('ArrowRight')).toEqual(['Titre 2', 1]);
    expect(go('End')).toEqual(['Rétablir', 1]);
    expect(go('ArrowRight')).toEqual(['Titre 1', 1]);
    expect(go('ArrowLeft')).toEqual(['Rétablir', 1]);
  });

  it("keeps the author's own writing until the text changes", async () => {
    const original = 'Titre\n===\n\n* un\n* deux\n';
    const fixture = await open(original);
    editor(fixture).commands.insertContentAt(1, 'x');
    expect(markdown(fixture)).toBe('# xTitre\n\n- un\n- deux');
    editor(fixture).commands.undo();
    expect(markdown(fixture)).toBe(original);
  });

  it('shows the placeholder only while there is no text', async () => {
    const fixture = await open();
    expect(root(fixture).querySelector('.markdown-editor__placeholder')?.textContent).toBe('Contexte');
    editor(fixture).commands.insertContent('a');
    fixture.detectChanges();
    expect(root(fixture).querySelector('.markdown-editor__placeholder')).toBeNull();
  });

  it('edits as Markdown a text it would lose something of', async () => {
    const fixture = await open('<kbd>Ctrl</kbd>');
    const field = root(fixture).querySelector<HTMLTextAreaElement>('.markdown-editor__plain textarea')!;
    expect(root(fixture).querySelector('.ProseMirror')).toBeNull();
    expect(field.value).toBe('<kbd>Ctrl</kbd>');
    field.value = '<kbd>Alt</kbd>';
    field.dispatchEvent(new Event('input'));
    expect(markdown(fixture)).toBe('<kbd>Alt</kbd>');
  });
});
