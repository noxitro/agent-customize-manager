import { i18n } from './i18n.svelte';

/** サーバーが返す文。日本語と英語の両方を持ち、画面の言語で選んで出す */
export type Text = { ja: string; en: string };

/** 画面に出す文字列。i18n.lang を読むので、言語を切り替えると描き直る */
export function tx(v: Text | null | undefined): string {
  if (v == null) return '';
  return v[i18n.lang] || v.ja || '';
}

/** 日本語の句点・全角の感嘆符・全角の疑問符(辞書の外に日本語の文字を置かないよう、符号で書く) */
const KUTEN = '\u3002';
const ZEN_EXCL = '\uff01';
const ZEN_QUES = '\uff1f';
/** 文の終わりと見なす文字(サーバーの text::Text::sentences と同じ組) */
const JA_ENDS = [KUTEN, ZEN_EXCL, ZEN_QUES, '!', '?'];
const EN_ENDS = ['.', '!', '?', ':', KUTEN, ZEN_EXCL, ZEN_QUES];

/**
 * サーバーの文(終わりの無い 1 節)を、画面の文と並べる 1 文にする。終わりが無ければ、画面の言語の句点を足す
 * (日本語は句点、英語はピリオド)
 */
export function sentence(s: string): string {
  if (!s) return s;
  const en = i18n.lang === 'en';
  return (en ? EN_ENDS : JA_ENDS).some((e) => s.endsWith(e)) ? s : s + (en ? '.' : KUTEN);
}

/** 同じ文をまとめるときのキー。言語を切り替えてもまとまりが変わらないよう、日本語で比べる */
export function textKey(v: Text | null | undefined): string {
  return v == null ? '' : v.ja;
}

// 受け取った値が文かどうか(isText)は problem.ts にある(node のテストから読めるように、runes を読まない側に置く)
