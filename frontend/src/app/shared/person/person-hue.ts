import { computed, Directive, input } from '@angular/core';
import { personColor } from './person-color';

/** Gives an avatar the colour of its person, the same on every page. */
@Directive({
  selector: 'gbt-avatar[name], gbt-user-chip[name]',
  standalone: true,
  host: { '[style.--person]': 'color()' },
})
export class PersonHue {
  name = input('');
  protected readonly color = computed(() => personColor(this.name()));
}
