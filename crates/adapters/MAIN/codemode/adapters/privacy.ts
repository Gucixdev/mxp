// Shared by the adapters that send free text to a third party (deepwiki): a check that the text does not look like it
// carries a secret, a local path or an e-mail address. It is a filter against accidents, not a data-loss tool: text
// can leak in ways no pattern sees. The answer names the KIND of the finding and never echoes the match.

const SECRET: [string, RegExp][] = [
  ["private key", /-{5}BEGIN [A-Z ]*PRIVATE KEY-{5}/],
  ["provider key (sk-, ghp_, github_pat_, AKIA, AIza, xox, glpat-)", /\b(?:sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{30,}|xox[abprs]-[A-Za-z0-9-]{10,}|glpat-[A-Za-z0-9_-]{16,})/],
  ["bearer token or JWT", /\b(?:Bearer\s+[A-Za-z0-9._~+\/-]{20,}|eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,})/],
  ["assignment of a secret (password=..., token: ...)", /\b(?:pass(?:word|wd)?|secret|token|api[_-]?key|access[_-]?key)\s*[:=]\s*["']?(?=[^\s"']*\d)[^\s"']{6,}/i],
];
// 32+ characters of base64-ish text with a digit and a letter that is not plain hex (a commit hash is fine to ask about)
const LONG = /[A-Za-z0-9+_-]{32,}/g;
const PATH = /(?:^|[\s"'`(=<])(?:~\/\S+|\/(?:home|Users|root|etc|var|tmp|mnt|opt|usr|srv|data|run|media|proc|sys)\/\S+|[A-Za-z]:\\\S+)/;
const EMAIL = /[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}/;

/** What `text` looks like it contains ("a secret (...)", "a local path", "an e-mail address"), or null when nothing. */
export function leaks(text: string): string | null {
  for (const [kind, re] of SECRET) if (re.test(text)) return `a secret (${kind})`;
  for (const m of text.matchAll(LONG)) if (/\d/.test(m[0]) && /[A-Za-z]/.test(m[0]) && !/^[0-9a-f]+$/i.test(m[0]) && !/^[a-z0-9_-]+$/.test(m[0])) return "a secret (long random-looking token)";
  if (PATH.test(text)) return "a local path";
  if (EMAIL.test(text)) return "an e-mail address";
  return null;
}
