import { Component, computed, inject, input } from '@angular/core';
import { DomSanitizer, SafeHtml } from '@angular/platform-browser';
import DOMPurify from 'dompurify';
import { hljs, languageForFileName } from './highlight';

/** Lines a file shows: a trailing newline ends the last line instead of starting a new one, and an empty file has one. */
export function lineCount(content: string): number {
  if (content === '') return 1;
  const breaks = content.split('\n').length - 1;
  return content.endsWith('\n') ? breaks : breaks + 1;
}

/** Highlighted source code. The optional line-number gutter is hidden from screen readers and from copied selections. */
@Component({
  selector: 'fg-code-view',
  standalone: true,
  template: `
    @if (lineNumbers()) {
      <div class="code-view code-view--numbered">
        <pre class="code-view__line-numbers" aria-hidden="true">{{ lineNumberText() }}</pre>
        <!-- Focusable so a keyboard user can scroll long lines sideways. -->
        <pre class="code-view__code" tabindex="0"><code class="hljs" [innerHTML]="renderedHtml()"></code></pre>
      </div>
    } @else {
      <pre class="code-view"><code class="hljs" [innerHTML]="renderedHtml()"></code></pre>
    }
  `,
  styleUrl: './code-view.scss',
})
export class CodeView {
  content = input.required<string>();
  fileName = input.required<string>();
  lineNumbers = input(false);

  private sanitizer = inject(DomSanitizer);

  protected lineNumberText = computed(() => Array.from({ length: lineCount(this.content()) }, (_, i) => i + 1).join('\n'));

  protected renderedHtml = computed<SafeHtml>(() => {
    const language = languageForFileName(this.fileName());
    const result = language && hljs.getLanguage(language) ? hljs.highlight(this.content(), { language }) : hljs.highlightAuto(this.content());
    return this.sanitizer.bypassSecurityTrustHtml(DOMPurify.sanitize(result.value));
  });
}
