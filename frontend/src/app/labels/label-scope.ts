/**
 * The scope and the value of a label such as `Priority/High`, `null` for a plain one. An issue carries at most one label
 * per scope. Same rule as the server: the last slash, with no space around it.
 */
export function splitLabel(name: string): { scope: string; value: string } | null {
  const match = /^(.*\S)\/(\S[^/]*)$/s.exec(name.trim());
  return match && { scope: match[1], value: match[2] };
}
