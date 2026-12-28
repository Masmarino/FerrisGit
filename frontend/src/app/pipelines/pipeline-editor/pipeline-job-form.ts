import { Component, computed, input, output } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Alert } from '@masmarino/gabarit/alert';
import { Badge } from '@masmarino/gabarit/badge';
import { Button } from '@masmarino/gabarit/button';
import { Checkbox } from '@masmarino/gabarit/checkbox';
import { GbtInput } from '@masmarino/gabarit/input';
import { Menu, MenuItem } from '@masmarino/gabarit/menu';
import { TagInput } from '@masmarino/gabarit/tag-input';
import { Textarea } from '@masmarino/gabarit/textarea';
import { HelpTip } from './help-tip';
import { BuilderJob, BuilderVariable } from './pipeline-builder-model';
import { JobRulesDto } from './pipeline-definitions.service';
import { conditionsOf } from './pipeline-board';
import { help } from './pipeline-help';
import { ProblemView } from './pipeline-problems';
import { knownTileSecrets } from './pipeline-catalog';
import { envNameProblem, isEnvName } from '../../repositories/ci-variable-name';
import { looksLikeSecret, referencedNames, unknownReferences } from './pipeline-references';
import { TranslocoPipe } from '@jsverse/transloco';

/** Images people often start from. A click fills the field, and anything else can still be typed. */
const IMAGE_SUGGESTIONS = ['alpine:3.24', 'rust:1', 'node:24', 'python:3.14', 'golang:1.27', 'docker:29-cli'];
const CACHE_SUGGESTIONS = ['cargo-home', 'cargo-target', 'npm', 'pip'];
/** One array for every empty rule: a new one on each change detection would look like a new value to `ngModel`. */
const NO_PATTERNS: string[] = [];

type RuleList = 'branches' | 'tags' | 'changes';

/**
 * The fields of one job, in the panel beside the board. It holds no state of its own: every change goes out as a patch that the editor
 * applies, so what is shown is always the editor's job.
 */
@Component({
  selector: 'fg-pipeline-job-form',
  standalone: true,
  imports: [TranslocoPipe, FormsModule, Alert, Badge, Button, Checkbox, GbtInput, Menu, MenuItem, TagInput, Textarea, HelpTip],
  templateUrl: './pipeline-job-form.html',
  styleUrl: './pipeline-job-form.scss',
})
export class PipelineJobForm {
  job = input.required<BuilderJob>();
  /** The jobs this one may wait for. */
  needOptions = input<string[]>([]);
  problems = input<ProblemView[]>([]);
  /** The repository's secret names, or `null` when this person cannot see them (only maintainers can). */
  secrets = input<string[] | null>(null);
  /** Whether this person can create secrets, so that a variable that is really a secret can be turned into one. */
  canManageSecrets = input(false);
  engine = input<string | null>(null);

  patch = output<Partial<BuilderJob>>();
  remove = output<void>();
  /** One of the job's variables is a secret in disguise: save it as a secret and take it out of the file. */
  makeSecret = output<number>();
  /** A secret the commands read does not exist yet. */
  createSecret = output<string>();

  protected readonly help = help();
  protected readonly imageSuggestions = IMAGE_SUGGESTIONS;
  protected readonly cacheSuggestions = computed(() => CACHE_SUGGESTIONS.filter((key) => !this.job().cache.includes(key)));

  /**
   * What can be ticked: the possible jobs, plus any job already waited for that is no longer possible, so that it can
   * be unticked.
   */
  protected readonly needChoices = computed(() => {
    const options = this.needOptions();
    return [...options, ...this.job().needs.filter((need) => !options.includes(need))];
  });

  protected readonly conditions = computed(() => conditionsOf(this.job()).join(', '));
  /** Shows the variables at once when one of them needs a look. */
  protected readonly hasExposedSecret = computed(() => this.job().variables.some((row) => this.looksSecret(row)));

  /** What can be inserted into a command: the job's own variables, then the repository's secrets. */
  protected readonly insertable = computed(() => {
    const own = this.job().variables.map((row) => row.key.trim()).filter((key) => isEnvName(key));
    return [...new Set([...own, ...(this.secrets() ?? [])])];
  });

  /** The repository secrets the commands read, and the names they read that do not exist. */
  protected readonly usedSecrets = computed(() => {
    const secrets = this.secrets();
    return secrets === null ? [] : referencedNames(this.job()).filter((name) => secrets.includes(name) && !this.hasVariable(name));
  });
  protected readonly unknown = computed(() => {
    const secrets = this.secrets();
    return secrets === null ? [] : unknownReferences(this.job(), secrets);
  });
  /** Names that are surely secrets nobody has created yet. A maintainer can create them from here. */
  protected readonly creatable = computed(() => (this.canManageSecrets() ? this.unknown().filter((name) => looksLikeSecret(name) || knownTileSecrets().includes(name)) : []));
  /** Why the job's caches do nothing, when they do: runners have none, and with both engines its tags send it to one. */
  protected readonly cachesIgnored = computed(() => {
    const { cache, tags } = this.job();
    if (cache.length === 0) {
      return null;
    }
    if (this.engine() === 'docker-runners') {
      return 'pipelines.jobForm.cachesIgnored';
    }
    return this.engine() === 'kubernetes-and-runners' && tags.length > 0 ? 'pipelines.jobForm.cachesIgnoredWithTags' : null;
  });

  /** The command typed in last, so that an inserted variable lands there, at the cursor. */
  private focused: { index: number; field: HTMLTextAreaElement | null } = { index: -1, field: null };

  private hasVariable(name: string): boolean {
    return this.job().variables.some((row) => row.key.trim() === name);
  }

  protected variableProblem(row: BuilderVariable): string | null {
    return envNameProblem(row.key.trim());
  }

  protected looksSecret(row: BuilderVariable): boolean {
    return row.value !== '' && looksLikeSecret(row.key.trim());
  }

  protected setCommand(index: number, text: string): void {
    this.patch.emit({ script: this.job().script.map((line, i) => (i === index ? text : line)) });
  }

  protected addCommand(): void {
    this.patch.emit({ script: [...this.job().script, ''] });
  }

  protected removeCommand(index: number): void {
    this.patch.emit({ script: this.job().script.filter((_, i) => i !== index) });
  }

  protected moveCommand(index: number, by: -1 | 1): void {
    const script = [...this.job().script];
    const target = index + by;
    if (target < 0 || target >= script.length) {
      return;
    }
    [script[index], script[target]] = [script[target], script[index]];
    this.patch.emit({ script });
  }

  protected noteFocus(index: number, event: Event): void {
    const field = event.target instanceof HTMLTextAreaElement ? event.target : null;
    this.focused = { index, field };
  }

  /** Writes `$NAME` at the cursor in the last command touched, or in a new command when there is none. */
  protected insert(name: string): void {
    const script = [...this.job().script];
    const token = `$${name}`;
    const { index } = this.focused;
    if (index < 0 || index >= script.length) {
      script.push(token);
      this.patch.emit({ script });
      return;
    }
    const field = this.focused.field;
    const line = script[index];
    const start = field?.selectionStart ?? line.length;
    const end = field?.selectionEnd ?? start;
    script[index] = `${line.slice(0, start)}${token}${line.slice(end)}`;
    this.patch.emit({ script });
  }

  protected setVariable(index: number, change: Partial<BuilderVariable>): void {
    this.patch.emit({ variables: this.job().variables.map((row, i) => (i === index ? { ...row, ...change } : row)) });
  }

  protected addVariable(): void {
    this.patch.emit({ variables: [...this.job().variables, { key: '', value: '' }] });
  }

  protected removeVariable(index: number): void {
    this.patch.emit({ variables: this.job().variables.filter((_, i) => i !== index) });
  }

  protected toggleNeed(name: string, checked: boolean): void {
    const needs = this.job().needs;
    this.patch.emit({ needs: checked ? [...needs.filter((need) => need !== name), name] : needs.filter((need) => need !== name) });
  }

  protected addCache(key: string): void {
    this.patch.emit({ cache: [...this.job().cache, key] });
  }

  protected ruleList(key: RuleList): string[] {
    return this.job().rules?.[key] ?? NO_PATTERNS;
  }

  protected setRuleList(key: RuleList, patterns: string[]): void {
    this.setRule(key, patterns.length > 0 ? patterns : undefined);
  }

  protected setRuleMergeRequests(checked: boolean): void {
    this.setRule('mergeRequests', checked ? true : undefined);
  }

  protected setRuleSchedules(checked: boolean): void {
    this.setRule('schedules', checked ? true : undefined);
  }

  protected setRuleManual(checked: boolean): void {
    this.setRule('manual', checked ? true : undefined);
  }

  /** A rule emptied is a key left out, and rules with no key left are no rules: the file refuses empty ones. */
  private setRule<K extends keyof JobRulesDto>(key: K, value: JobRulesDto[K]): void {
    const rules = { ...this.job().rules };
    if (value === undefined) {
      delete rules[key];
    } else {
      rules[key] = value;
    }
    this.patch.emit({ rules: Object.keys(rules).length > 0 ? rules : undefined });
  }
}
