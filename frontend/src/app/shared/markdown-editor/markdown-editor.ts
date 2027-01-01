import { afterNextRender, Component, computed, DestroyRef, ElementRef, inject, input, model, OnInit, signal, viewChild } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { Icon } from '@masmarino/gabarit/icon';
import { GbtInput } from '@masmarino/gabarit/input';
import { Textarea } from '@masmarino/gabarit/textarea';
import { ChainedCommands, Editor } from '@tiptap/core';
import { FormsModule } from '@angular/forms';
import { MARKDOWN_EXTENSIONS, readMarkdown, survivesEditing, writeMarkdown } from './markdown-document';

interface Tool {
  icon: string;
  /** Translation key. */
  name: string;
  /** Shown after the name. `Mod` is Ctrl, or ⌘ on a Mac. Those in Ctrl+Alt aren't shown: many keyboards type with them. */
  keys?: string;
  run: (chain: ChainedCommands) => ChainedCommands;
  /** Without it, the tool is an action rather than a switch: undo, redo. */
  active?: (editor: Editor) => boolean;
  available?: (editor: Editor) => boolean;
}

const heading = (level: 1 | 2 | 3, name: string): Tool => ({
  icon: `heading-${level}`,
  name,
  run: (chain) => chain.toggleHeading({ level }),
  active: (editor) => editor.isActive('heading', { level }),
});

const LINK: Tool = { icon: 'link', name: 'markdownEditor.link', run: (chain) => chain, active: (editor) => editor.isActive('link') };

const TOOLS: Tool[][] = [
  [heading(1, 'markdownEditor.heading1'), heading(2, 'markdownEditor.heading2'), heading(3, 'markdownEditor.heading3')],
  [
    { icon: 'bold', name: 'markdownEditor.bold', keys: 'Mod+B', run: (chain) => chain.toggleBold(), active: (editor) => editor.isActive('bold') },
    { icon: 'italic', name: 'markdownEditor.italic', keys: 'Mod+I', run: (chain) => chain.toggleItalic(), active: (editor) => editor.isActive('italic') },
    { icon: 'strikethrough', name: 'markdownEditor.strike', keys: 'Mod+Shift+S', run: (chain) => chain.toggleStrike(), active: (editor) => editor.isActive('strike') },
    { icon: 'code', name: 'markdownEditor.code', keys: 'Mod+E', run: (chain) => chain.toggleCode(), active: (editor) => editor.isActive('code') },
    LINK,
  ],
  [
    { icon: 'list', name: 'markdownEditor.bulletList', keys: 'Mod+Shift+8', run: (chain) => chain.toggleBulletList(), active: (editor) => editor.isActive('bulletList') },
    { icon: 'list-ordered', name: 'markdownEditor.orderedList', keys: 'Mod+Shift+7', run: (chain) => chain.toggleOrderedList(), active: (editor) => editor.isActive('orderedList') },
    { icon: 'list-todo', name: 'markdownEditor.taskList', keys: 'Mod+Shift+9', run: (chain) => chain.toggleTaskList(), active: (editor) => editor.isActive('taskList') },
  ],
  [
    { icon: 'quote', name: 'markdownEditor.quote', keys: 'Mod+Shift+B', run: (chain) => chain.toggleBlockquote(), active: (editor) => editor.isActive('blockquote') },
    { icon: 'square-code', name: 'markdownEditor.codeBlock', run: (chain) => chain.toggleCodeBlock(), active: (editor) => editor.isActive('codeBlock') },
  ],
  [
    { icon: 'undo-2', name: 'markdownEditor.undo', keys: 'Mod+Z', run: (chain) => chain.undo(), available: (editor) => editor.can().undo() },
    { icon: 'redo-2', name: 'markdownEditor.redo', keys: 'Mod+Shift+Z', run: (chain) => chain.redo(), available: (editor) => editor.can().redo() },
  ],
];

const onApple = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
const shownKeys = (keys: string): string => (onApple ? keys.replace('Mod', '⌘').replace('Shift', '⇧').replaceAll('+', '') : keys.replace('Mod', 'Ctrl'));

/** `example.org/a` is an address too; a path, an anchor or anything with a scheme is left as it is. */
const completeAddress = (address: string): string => (/^([a-z][a-z\d+.-]*:|[/#?.])/i.test(address) ? address : `https://${address}`);

let nextId = 0;

/**
 * Writes Markdown without showing it: the text is formatted as it is typed, and `markdown` follows. Loads a whole
 * editor: put it in a `@defer`. `markdown` is read once, when the component is created.
 */
@Component({
  selector: 'fg-markdown-editor',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Button, GbtInput, Icon, Textarea],
  templateUrl: './markdown-editor.html',
  styleUrl: './markdown-editor.scss',
})
export class MarkdownEditor implements OnInit {
  label = input.required<string>();
  placeholder = input('');
  markdown = model('');

  private host = viewChild<ElementRef<HTMLElement>>('surface');
  private element = inject<ElementRef<HTMLElement>>(ElementRef);
  private editor = signal<Editor | null>(null);
  /** Changes with the text and the selection, which the editor keeps outside of Angular. */
  private revision = signal(0);

  protected readonly id = `markdown-editor-${nextId++}`;
  /** The text holds something the editor would lose: it's edited as it is written. */
  protected plain = signal(false);
  protected empty = signal(true);
  /** The tool the Tab key stops on: one stop for the whole toolbar, then the arrows. */
  protected stop = signal(0);
  protected linkOpen = signal(false);
  protected address = signal('');

  protected groups = computed(() => {
    this.revision();
    const editor = this.editor();
    let position = 0;
    return TOOLS.map((tools) =>
      tools.map((tool) => ({
        tool,
        position: position++,
        keys: tool.keys ? shownKeys(tool.keys) : null,
        pressed: tool.active ? !!editor && tool.active(editor) : null,
        disabled: !editor || (tool.available ? !tool.available(editor) : false),
      })),
    );
  });
  protected onLink = computed(() => {
    this.revision();
    return !!this.editor()?.isActive('link');
  });

  constructor() {
    afterNextRender(() => this.start());
    inject(DestroyRef).onDestroy(() => this.editor()?.destroy());
  }

  ngOnInit(): void {
    this.plain.set(!survivesEditing(this.markdown()));
  }

  private start(): void {
    const surface = this.host()?.nativeElement;
    if (!surface) {
      return;
    }
    const original = this.markdown();
    const document = readMarkdown(original);
    // What the untouched text becomes once written back: until it differs, the author's own writing is kept.
    const untouched = writeMarkdown(document);
    const editor = new Editor({
      element: surface,
      extensions: MARKDOWN_EXTENSIONS,
      content: document.toJSON(),
      // Keeps the line being written clear of the tools, which lie over the text on a phone.
      editorProps: { scrollMargin: 64, scrollThreshold: 64, attributes: { role: 'textbox', 'aria-multiline': 'true', 'aria-label': this.label(), 'aria-placeholder': this.placeholder(), class: 'markdown-view' } },
      onUpdate: ({ editor }) => {
        const written = writeMarkdown(editor.state.doc);
        this.markdown.set(written === untouched ? original : written);
      },
      onTransaction: ({ editor }) => {
        this.empty.set(editor.isEmpty);
        this.revision.update((revision) => revision + 1);
      },
    });
    this.empty.set(editor.isEmpty);
    this.editor.set(editor);
  }

  protected use(tool: Tool, position: number): void {
    const editor = this.editor();
    if (!editor) {
      return;
    }
    this.stop.set(position);
    if (tool === LINK) {
      this.openLink(editor);
    } else {
      tool.run(editor.chain().focus()).run();
    }
  }

  /** The arrows move in the toolbar, as in any other. */
  protected onToolbarKey(event: KeyboardEvent): void {
    const buttons = Array.from((event.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>('button'));
    const last = buttons.length - 1;
    const from = buttons.indexOf(event.target as HTMLButtonElement);
    const to = { ArrowRight: from === last ? 0 : from + 1, ArrowLeft: from === 0 ? last : from - 1, Home: 0, End: last }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      this.stop.set(to);
      buttons[to].focus();
    }
  }

  private openLink(editor: Editor): void {
    this.address.set((editor.getAttributes('link')['href'] as string | undefined) ?? '');
    this.linkOpen.set(true);
    setTimeout(() => this.element.nativeElement.querySelector<HTMLInputElement>('.markdown-editor__address input')?.focus());
  }

  /** Enter would send the form around the editor, and Escape would close its dialog. */
  protected onLinkKey(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.stopPropagation();
      this.closeLink();
    } else if (event.key === 'Enter' && (event.target as HTMLElement).tagName === 'INPUT') {
      event.preventDefault();
      this.applyLink();
    }
  }

  protected applyLink(): void {
    const address = this.address().trim();
    if (!address) {
      this.removeLink();
      return;
    }
    const editor = this.editor()!;
    const href = completeAddress(address);
    const chain = editor.chain().focus().extendMarkRange('link');
    if (editor.state.selection.empty && !editor.isActive('link')) {
      chain.insertContent({ type: 'text', text: address, marks: [{ type: 'link', attrs: { href } }] }).run();
    } else {
      chain.setLink({ href }).run();
    }
    this.linkOpen.set(false);
  }

  protected removeLink(): void {
    this.editor()!.chain().focus().extendMarkRange('link').unsetLink().run();
    this.linkOpen.set(false);
  }

  protected closeLink(): void {
    this.linkOpen.set(false);
    this.editor()?.commands.focus();
  }
}
