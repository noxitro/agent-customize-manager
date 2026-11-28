import { i18n } from './i18n.svelte';

/** サーバーが返す文。日本語と英語の両方を持ち、画面の言語で選んで出す */
export type Text = { ja: string; en: string };

/** 画面に出す文字列。i18n.lang を読むので、言語を切り替えると描き直る */
export function tx(v: Text | null | undefined): string {
  if (v == null) return '';
  return v[i18n.lang] || v.ja || '';
}

/** 同じ文をまとめるときのキー。言語を切り替えてもまとまりが変わらないよう、日本語で比べる */
export function textKey(v: Text | null | undefined): string {
  return v == null ? '' : v.ja;
}

/** 受け取った値が文か(ja と en を文字列で持つオブジェクト) */
export function isText(v: unknown): v is Text {
  if (v == null || typeof v !== 'object') return false;
  const o = v as Record<string, unknown>;
  return typeof o.ja === 'string' && typeof o.en === 'string';
}
