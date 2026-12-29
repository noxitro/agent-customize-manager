/**
 * acm 自身の更新。新しい版の確認とダウンロードは acm.exe が裏で行い、画面は状態を読んで知らせるだけ。
 * 準備ができた版は「再起動して更新」で入れる。押さなくても、acm を閉じたときに入る
 */
import type { Text } from './text';

export interface AppUpdate {
  current: string;
  /** インストールした acm だけが更新できる(ビルドしたフォルダーから起動したものは false) */
  supported: boolean;
  state: 'idle' | 'checking' | 'latest' | 'downloading' | 'ready' | 'installing' | 'failed';
  version?: string;
  problem?: Text;
}

/** 専用のウィンドウで動いている(ウィンドウを閉じれば終わるので「終了」を出さない) */
export const DESKTOP = typeof window !== 'undefined' && '__ACM_DESKTOP__' in window;

export const appUpdate = $state<{ value: AppUpdate | null }>({ value: null });

const BUSY = 1000;
const QUIET = 30_000;
let timer: ReturnType<typeof setTimeout> | undefined;

async function call(path = '', method = 'GET') {
  if (timer !== undefined) clearTimeout(timer);
  try {
    const res = await fetch(`/api/app-update${path}`, { method, credentials: 'same-origin' });
    if (res.ok) appUpdate.value = (await res.json()) as AppUpdate;
    // セッションが切れた・この口が無い(開発サーバー)
    else return;
  } catch {
    // acm.exe に届かない: 次の回にまた読む
  }
  if (appUpdate.value && !appUpdate.value.supported) return;
  const s = appUpdate.value?.state;
  const busy = s === 'checking' || s === 'downloading';
  timer = setTimeout(() => void call(), busy ? BUSY : QUIET);
}

export const watchAppUpdate = () => {
  // 起動の直後は、ウィンドウの側が更新を受け持つ準備をしている
  timer = setTimeout(() => void call(), BUSY);
  return () => clearTimeout(timer);
};
export const checkAppUpdate = () => call('/check', 'POST');
export const installAppUpdate = () => call('/install', 'POST');
