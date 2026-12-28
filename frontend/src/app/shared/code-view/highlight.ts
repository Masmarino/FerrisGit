// Only the languages below (see EXTENSION_TO_LANGUAGE) go on highlight.js core; the full package would add about 170
// unused ones to the repositories chunk.
import hljs from 'highlight.js/lib/core';
import bash from 'highlight.js/lib/languages/bash';
import c from 'highlight.js/lib/languages/c';
import cpp from 'highlight.js/lib/languages/cpp';
import css from 'highlight.js/lib/languages/css';
import dockerfile from 'highlight.js/lib/languages/dockerfile';
import go from 'highlight.js/lib/languages/go';
import ini from 'highlight.js/lib/languages/ini';
import java from 'highlight.js/lib/languages/java';
import javascript from 'highlight.js/lib/languages/javascript';
import json from 'highlight.js/lib/languages/json';
import markdown from 'highlight.js/lib/languages/markdown';
import python from 'highlight.js/lib/languages/python';
import ruby from 'highlight.js/lib/languages/ruby';
import rust from 'highlight.js/lib/languages/rust';
import scss from 'highlight.js/lib/languages/scss';
import sql from 'highlight.js/lib/languages/sql';
import typescript from 'highlight.js/lib/languages/typescript';
import xml from 'highlight.js/lib/languages/xml';
import yaml from 'highlight.js/lib/languages/yaml';

hljs.registerLanguage('bash', bash);
hljs.registerLanguage('c', c);
hljs.registerLanguage('cpp', cpp);
hljs.registerLanguage('css', css);
hljs.registerLanguage('dockerfile', dockerfile);
hljs.registerLanguage('go', go);
hljs.registerLanguage('ini', ini);
hljs.registerLanguage('java', java);
hljs.registerLanguage('javascript', javascript);
hljs.registerLanguage('json', json);
hljs.registerLanguage('markdown', markdown);
hljs.registerLanguage('python', python);
hljs.registerLanguage('ruby', ruby);
hljs.registerLanguage('rust', rust);
hljs.registerLanguage('scss', scss);
hljs.registerLanguage('sql', sql);
hljs.registerLanguage('typescript', typescript);
hljs.registerLanguage('xml', xml);
hljs.registerLanguage('yaml', yaml);

const EXTENSION_TO_LANGUAGE: Record<string, string> = {
  rs: 'rust',
  ts: 'typescript',
  tsx: 'typescript',
  js: 'javascript',
  jsx: 'javascript',
  html: 'xml',
  scss: 'scss',
  css: 'css',
  json: 'json',
  md: 'markdown',
  sh: 'bash',
  bash: 'bash',
  yml: 'yaml',
  yaml: 'yaml',
  toml: 'ini',
  sql: 'sql',
  py: 'python',
  rb: 'ruby',
  go: 'go',
  java: 'java',
  c: 'c',
  h: 'c',
  cpp: 'cpp',
  hpp: 'cpp',
  dockerfile: 'dockerfile',
};

/** A highlight.js language from a file extension; `null` falls back to auto-detection. */
export function languageForFileName(fileName: string): string | null {
  const baseName = fileName.split('/').pop() ?? fileName;
  const dotIndex = baseName.lastIndexOf('.');
  const extension = (dotIndex === -1 ? baseName : baseName.slice(dotIndex + 1)).toLowerCase();
  return EXTENSION_TO_LANGUAGE[extension] ?? null;
}

/** Beyond this a line is data rather than code, and colouring it is slow. */
const MAX_LINE = 1000;

/**
 * One line of code as HTML, `null` when there is nothing to colour. Lines are read one by one, so a comment or a string
 * that spans several is only coloured on the lines that say so.
 */
export function highlightLine(content: string, fileName: string): string | null {
  const language = languageForFileName(fileName);
  if (!language || content.length > MAX_LINE || content.trim() === '') {
    return null;
  }
  return hljs.highlight(content, { language }).value;
}

export { hljs };
