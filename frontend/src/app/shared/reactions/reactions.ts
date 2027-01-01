import { Component, computed, inject, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Icon } from '@masmarino/gabarit/icon';
import { Popover } from '@masmarino/gabarit/popover';
import { MeService } from '../../shell/me.service';
import { t } from '../i18n/translator';
import { ReactionsStore } from './reactions.store';

/** Every reaction there is, as the server has them. */
const PALETTE = [
  { name: 'thumbs_up', emoji: '👍', label: () => t('reactions.thumbsUp') },
  { name: 'thumbs_down', emoji: '👎', label: () => t('reactions.thumbsDown') },
  { name: 'laugh', emoji: '😄', label: () => t('reactions.laugh') },
  { name: 'hooray', emoji: '🎉', label: () => t('reactions.hooray') },
  { name: 'confused', emoji: '😕', label: () => t('reactions.confused') },
  { name: 'heart', emoji: '❤️', label: () => t('reactions.heart') },
  { name: 'rocket', emoji: '🚀', label: () => t('reactions.rocket') },
  { name: 'eyes', emoji: '👀', label: () => t('reactions.eyes') },
];

/** The reactions to a description or a comment, and the button to add one. Needs a page with a `ReactionsStore`. */
@Component({
  selector: 'fg-reactions',
  standalone: true,
  imports: [Icon, Popover, TranslocoPipe],
  templateUrl: './reactions.html',
  styleUrl: './reactions.scss',
})
export class Reactions {
  /** `null` for the description. */
  commentId = input.required<string | null>();

  private store = inject(ReactionsStore, { optional: true });
  private me = inject(MeService);

  protected shown = computed(() => this.store?.loaded() ?? false);
  protected chips = computed(() =>
    (this.store?.of(this.commentId()) ?? []).map((reaction) => {
      const label = PALETTE.find(({ name }) => name === reaction.name)?.label() ?? reaction.name;
      return {
        name: reaction.name,
        emoji: reaction.emoji,
        count: reaction.users.length,
        mine: reaction.users.some((user) => user.id === this.me.id()),
        people: t('reactions.by', { reaction: label, names: reaction.users.map((user) => user.username).join(', ') }),
      };
    }),
  );
  protected palette = computed(() => {
    const mine = new Set(this.chips().filter((chip) => chip.mine).map((chip) => chip.name));
    return PALETTE.map(({ name, emoji, label }) => ({ name, emoji, label: label(), mine: mine.has(name) }));
  });

  protected toggle(name: string, mine: boolean): void {
    this.store?.set(this.commentId(), name, !mine);
  }
}
