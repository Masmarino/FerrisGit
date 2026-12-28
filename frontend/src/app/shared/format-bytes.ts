import { formatBytes as gabaritFormatBytes } from '@masmarino/gabarit/format';

/** A size in multiples of 1024 under the everyday labels, "38,2 Go" or "38.2 GB", as ArtiFerris writes it; Gabarit writes "38,2 Gio". */
export function formatBytes(bytes: number, locale: string): string {
  return gabaritFormatBytes(bytes, locale).replace(/([KMGTPE])i/, '$1');
}
