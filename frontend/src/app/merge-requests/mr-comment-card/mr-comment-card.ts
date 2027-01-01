import { Component, computed, input } from '@angular/core';
import { Avatar } from '@masmarino/gabarit/avatar';
import { Card, CardHeader } from '@masmarino/gabarit/card';
import { GbtDateTimePipe, GbtRelativeTimePipe } from '@masmarino/gabarit/format';
import { authorName } from '../merge-request-presentation';
import { UserRef } from '../merge-requests.service';
import { t } from '../../shared/i18n/translator';
import { MarkdownView } from '../../shared/markdown-view/markdown-view';
import { Reactions } from '../../shared/reactions/reactions';
import { PersonHue } from '../../shared/person/person-hue';

@Component({
  selector: 'fg-mr-comment-card',
  standalone: true,
  imports: [PersonHue, Reactions, MarkdownView, Avatar, Card, CardHeader, GbtDateTimePipe, GbtRelativeTimePipe],
  templateUrl: './mr-comment-card.html',
  styleUrl: './mr-comment-card.scss',
})
export class MrCommentCard {
  /** `null` for the description. */
  commentId = input<string | null>(null);
  author = input<UserRef | null>(null);
  createdAt = input.required<string>();
  body = input.required<string>();
  verb = input(t('issues.commentedVerb'));
  badge = input<string | null>(null);

  protected authorName = computed(() => authorName(this.author()));
}
