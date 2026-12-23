import { Component, ElementRef, input, output, viewChild } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { Button } from '@masmarino/gabarit/button';
import { Card, CardHeader } from '@masmarino/gabarit/card';
import { IconMarker } from '@masmarino/gabarit/icon-marker';
import { SecretReveal } from '@masmarino/gabarit/secret-reveal';

let nextId = 0;

/** A token the server just issued, shown this once. */
@Component({
  selector: 'fg-runner-token',
  standalone: true,
  imports: [TranslocoPipe, Button, Card, CardHeader, IconMarker, SecretReveal],
  templateUrl: './runner-token.html',
  styleUrl: './runner-token.scss',
})
export class RunnerToken {
  heading = input.required<string>();
  /** What to do with it. Our own translation, never user content: it is rendered as HTML. */
  usage = input.required<string>();
  token = input.required<string>();
  dismissed = output<void>();

  protected readonly headingId = `runner-token-heading-${nextId++}`;
  private card = viewChild.required<ElementRef<HTMLElement>>('tokenCard');

  focus(): void {
    this.card().nativeElement.focus();
  }
}
