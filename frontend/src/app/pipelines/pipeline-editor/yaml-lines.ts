/** The lines a job takes in the file the server writes, from 0, `to` excluded. */
export function linesOfJob(yaml: string, name: string): { from: number; to: number } | null {
  const lines = yaml.split('\n');
  const jobs = lines.indexOf('jobs:');
  const indent = lines[jobs + 1]?.match(/^\s+/)?.[0];
  if (jobs === -1 || !indent) {
    return null;
  }
  const isKey = (line: string) => line.startsWith(indent) && /[^\s-]/.test(line.charAt(indent.length));
  const keys = [`${name}:`, `'${name}':`, `"${name}":`];
  const from = lines.findIndex((line, i) => i > jobs && isKey(line) && keys.includes(line.trim()));
  if (from === -1) {
    return null;
  }
  const next = lines.findIndex((line, i) => i > from && line !== '' && (isKey(line) || !line.startsWith(indent)));
  let to = next === -1 ? lines.length : next;
  while (lines[to - 1] === '') {
    to--;
  }
  return { from, to };
}
