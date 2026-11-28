import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fixture, sampleContent, text } from './dev/fixtures';
import { marketDetail, marketFixture } from './dev/market-fixtures';
import { applyPlanOf, backupList, makePlan, restorePlanOf, updateDevApi } from './dev/write-fixtures';
import { MARKET_SORTS, PREF_KEYS, readPrefs } from './src/lib/boot';
import type { MarketSorts, PlanRequest, Prefs } from './src/lib/types';

const BAD_REQUEST = text('要求の形式が正しくありません。', 'The request is not in the expected form.');
const badRequest = { error: 'bad_request', message: BAD_REQUEST, lines: [BAD_REQUEST] };

/** 開発用の画面の設定(メモリだけ。~/.acm/prefs.json には書かない。開発サーバーを止めると消える) */
let devPrefs: Prefs = {};

/**
 * PATCH /api/prefs の本文をマージする(acm.exe と同じ規則: 知っているキーだけ・値の null はキーを消す・
 * marketSort は種類ごとにマージする・種類に無い並べ替えは受けない)。合わなければ null(422 にする)
 */
function patchDevPrefs(cur: Prefs, body: unknown): Prefs | null {
  if (body === null || typeof body !== 'object' || Array.isArray(body)) return null;
  const next: Prefs = { ...cur };
  for (const [k, v] of Object.entries(body)) {
    if (!(PREF_KEYS as readonly string[]).includes(k)) return null;
    if (k === 'marketSort') {
      if (v === null) {
        delete next.marketSort;
        continue;
      }
      if (typeof v !== 'object' || Array.isArray(v)) return null;
      const ms: Record<string, string> = { ...next.marketSort };
      for (const [mk, mv] of Object.entries(v)) {
        if (!Object.hasOwn(MARKET_SORTS, mk)) return null;
        if (mv === null) {
          delete ms[mk];
          continue;
        }
        const got = readPrefs({ marketSort: { [mk]: mv } }).marketSort?.[mk as keyof MarketSorts];
        if (!got) return null;
        ms[mk] = got;
      }
      if (Object.keys(ms).length) next.marketSort = ms as MarketSorts;
      else delete next.marketSort;
      continue;
    }
    if (v === null) {
      delete next[k as keyof Prefs];
      continue;
    }
    const got = readPrefs({ [k]: v });
    if (!(k in got)) return null;
    Object.assign(next, got);
  }
  return next;
}

// 開発サーバーだけで使う API の代役。本番ビルドには入らない(src から import しない)。
function devApi(): Plugin {
  return {
    name: 'acm-dev-api',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/api', (req, res) => {
        res.setHeader('Content-Type', 'application/json; charset=utf-8');
        // 画面の設定(GET・PATCH)。起動しただけでは PATCH が来ないことを、ここへの要求で確かめられる
        if (/^\/prefs(\?|$)/.test(req.url ?? '')) {
          if (req.method === 'GET') return res.end(JSON.stringify(devPrefs));
          if (req.method !== 'PATCH') {
            res.statusCode = 405;
            return res.end('{}');
          }
          let raw = '';
          req.on('data', (c) => (raw += c));
          req.on('end', () => {
            let next: Prefs | null = null;
            if (String(req.headers['content-type'] ?? '').startsWith('application/json') && raw.length <= 4096) {
              try {
                next = patchDevPrefs(devPrefs, JSON.parse(raw));
              } catch {
                next = null;
              }
            }
            if (!next) {
              res.statusCode = 422;
              return res.end(JSON.stringify(badRequest));
            }
            devPrefs = next;
            res.end(JSON.stringify(devPrefs));
          });
          return;
        }
        const m = req.method === 'GET' ? req.url?.match(/^\/assets\/([^/?]+)\/content/) : null;
        if (m) {
          const asset = fixture.assets.find((x) => x.id === decodeURIComponent(m[1]));
          if (!asset?.contentFile) { res.statusCode = 404; return res.end('{}'); }
          return res.end(JSON.stringify({ file: asset.contentFile, path: asset.path ?? '', text: sampleContent(asset.name), truncated: false }));
        }
        if (req.method === 'GET' && req.url?.startsWith('/assets')) {
          const mode = new URL(req.url, 'http://x').searchParams.get('mode');
          if (mode === 'empty') return res.end(JSON.stringify({ assets: [], harnesses: fixture.harnesses }));
          if (mode === 'error') { res.statusCode = 500; return res.end('{}'); }
          return res.end(JSON.stringify(fixture));
        }
        const mode = new URL(req.url ?? '/', 'http://x').searchParams.get('mode');
        const item = req.method === 'GET' ? req.url?.match(/^\/market\/items\/([^/?]+)/) : null;
        if (item) {
          const d = marketDetail(decodeURIComponent(item[1]));
          if (!d) { res.statusCode = 404; return res.end('{}'); }
          return setTimeout(() => res.end(JSON.stringify(d)), 400);
        }
        const list = (req.method === 'GET' && /^\/market(\?|$)/.test(req.url ?? '')) || (req.method === 'POST' && req.url?.startsWith('/market/refresh'));
        if (list) {
          if (mode === 'error') { res.statusCode = 500; return res.end('{}'); }
          // 読み込み中と更新中の表示を確かめられるよう、少し待たせる
          return setTimeout(() => res.end(JSON.stringify(marketFixture(mode))), req.method === 'POST' ? 1200 : 600);
        }
        // 書き込み(P4a)。少し待たせて、確認中・適用中の表示を確かめられるようにする
        const send = (r: { status: number; body: unknown }, wait = 500) =>
          setTimeout(() => {
            res.statusCode = r.status;
            res.end(JSON.stringify(r.body));
          }, wait);
        if (req.method === 'GET' && req.url?.startsWith('/backups')) return send({ status: 200, body: backupList(mode) }, 300);
        const restore = req.method === 'POST' ? req.url?.match(/^\/backups\/([^/?]+)\/restore-plan/) : null;
        if (restore) return send(restorePlanOf(decodeURIComponent(restore[1]), mode));
        const apply = req.method === 'POST' ? req.url?.match(/^\/plans\/([^/?]+)\/apply/) : null;
        if (apply || (req.method === 'POST' && /^\/plans(\?|$)/.test(req.url ?? ''))) {
          let raw = '';
          req.on('data', (c) => (raw += c));
          req.on('end', () => {
            let body: Record<string, unknown> = {};
            try {
              body = JSON.parse(raw || '{}');
            } catch {
              return send({ status: 422, body: badRequest }, 0);
            }
            if (apply) return send(applyPlanOf(fixture, decodeURIComponent(apply[1]), String(body.digest ?? ''), mode), 900);
            send(makePlan(fixture, body as unknown as PlanRequest, mode));
          });
          return;
        }
        if (req.method === 'POST' && req.url?.startsWith('/shutdown')) return res.end('{"ok":true}');
        if (req.method === 'GET' && req.url?.startsWith('/health')) return res.end('{"ok":true,"version":"dev"}');
        res.statusCode = 404;
        res.end('{}');
      });
    },
  };
}

export default defineConfig({
  // 更新の代役(updateDevApi)は devApi より前に置く(GET /api/assets?mode=… と更新の経路を受け持ち、ほかは次へ渡す)
  plugins: [svelte(), updateDevApi(), devApi()],
  build: { outDir: 'dist', emptyOutDir: true, target: 'es2022', assetsInlineLimit: 0 },
  server: { host: '127.0.0.1', port: 5174, strictPort: true },
});
