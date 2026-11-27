/**
 * 訳文の {name} を params の値で置き換える(i18n.svelte.ts の t() が使う)。
 * - 1 回の走査で置き換えるので、値の中に {x} があっても、それは置き換えない。
 * - params に無い {x} は、そのまま残す。
 * runes を使わないので、node のテスト(scripts/test-t.mjs)からそのまま読める。
 */
export function fill(s: string, params?: Record<string, string | number>): string {
  if (!params) return s;
  return s.replace(/\{(\w+)\}/g, (m, k: string) => (Object.hasOwn(params, k) ? String(params[k]) : m));
}
