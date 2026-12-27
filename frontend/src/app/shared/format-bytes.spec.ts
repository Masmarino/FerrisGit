import { formatBytes } from './format-bytes';

const plain = (value: string) => value.replace(/\s/g, ' ');

describe('formatBytes', () => {
  it('divides by 1024 and keeps the everyday labels', () => {
    expect(plain(formatBytes(1536, 'fr'))).toBe('1,5 Ko');
    expect(plain(formatBytes(3 * 1024 ** 3, 'fr'))).toBe('3 Go');
    expect(plain(formatBytes(3 * 1024 ** 2, 'en'))).toBe('3 MB');
  });

  it('leaves bytes alone', () => {
    expect(plain(formatBytes(12, 'fr'))).toBe('12 o');
  });
});
