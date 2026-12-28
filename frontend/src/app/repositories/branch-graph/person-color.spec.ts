import { personColor } from './person-color';

describe('personColor', () => {
  it('gives the same colour to the same person, among the six', () => {
    expect(personColor('Noa')).toBe(personColor('noa'));
    for (const name of ['noa', 'camille', 'inès', '']) {
      expect(personColor(name)).toMatch(/^var\(--fg-person-[1-6]\)$/);
    }
  });
});
