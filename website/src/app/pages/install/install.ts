import { ChangeDetectionStrategy, Component } from '@angular/core'
import { TranslocoPipe } from '@jsverse/transloco'
import { usePageMeta } from '../../seo/page-meta'
import { CodeBlock } from '../../shared/code-block/code-block'
import { Cta } from '../../shared/cta/cta'
import { InlineCodePipe } from '../../shared/inline-code.pipe'
import { Install } from '../../shared/install/install'
import { DOCS } from '../../shared/links'
import { PageHead } from '../../shared/page-head/page-head'
import { FGIT_COMMANDS } from '../../shared/snippets'

@Component({
  selector: 'app-install-page',
  imports: [TranslocoPipe, CodeBlock, Cta, InlineCodePipe, Install, PageHead],
  templateUrl: './install.html',
  styleUrl: './install.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class InstallPage {
  protected readonly docs = DOCS
  protected readonly cliCommands = FGIT_COMMANDS

  constructor() {
    usePageMeta('install')
  }
}
