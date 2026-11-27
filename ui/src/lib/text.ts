import { i18n } from './i18n.svelte';

/** サーバーが返す文。日本語と英語の両方を持ち、画面の言語で選んで出す */
export type Text = { ja: string; en: string };

/**
 * サーバーの文として受け付けるもの。string は移行の間だけ受ける(今のサーバーと開発用の fixture は、
 * まだ日本語の文字列を返す)。すべてが Text になったら、Text だけに絞る。
 */
export type TextLike = Text | string | null | undefined;

/** 画面に出す文字列。i18n.lang を読むので、言語を切り替えると描き直る */
export function tx(v: TextLike): string {
  if (v == null) return '';
  if (typeof v === 'string') return v;
  return v[i18n.lang] || v.ja || '';
}

/** 同じ文をまとめるときのキー。言語を切り替えてもまとまりが変わらないよう、日本語で比べる */
export function textKey(v: TextLike): string {
  if (v == null) return '';
  return typeof v === 'string' ? v : v.ja;
}

/** 受け取った値が文として使えるか(string か、ja と en を持つオブジェクト) */
export function isTextLike(v: unknown): v is TextLike {
  if (v == null || typeof v === 'string') return true;
  if (typeof v !== 'object') return false;
  const o = v as Record<string, unknown>;
  return typeof o.ja === 'string' && typeof o.en === 'string';
}
