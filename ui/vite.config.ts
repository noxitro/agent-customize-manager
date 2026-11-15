import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fixture, sampleContent } from './dev/fixtures';
import { marketDetail, marketFixture } from './dev/market-fixtures';
import { applyPlanOf, backupList, makePlan, restorePlanOf } from './dev/write-fixtures';
import type { PlanRequest } from './src/lib/types';

// 開発サーバーだけで使う API の代役。本番ビルドには入らない(src から import しない)。
function devApi(): Plugin {
  return {
    name: 'acm-dev-api',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/api', (req, res) => {
        res.setHeader('Content-Type', 'application/json; charset=utf-8');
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
        if (restore) return send(restorePlanOf(decodeURIComponent(restore[1])));
        const apply = req.method === 'POST' ? req.url?.match(/^\/plans\/([^/?]+)\/apply/) : null;
        if (apply || (req.method === 'POST' && /^\/plans(\?|$)/.test(req.url ?? ''))) {
          let raw = '';
          req.on('data', (c) => (raw += c));
          req.on('end', () => {
            let body: Record<string, unknown> = {};
            try {
              body = JSON.parse(raw || '{}');
            } catch {
              return send({ status: 422, body: { error: 'bad_request', message: '要求の形式が正しくありません' } }, 0);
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
  plugins: [svelte(), devApi()],
  build: { outDir: 'dist', emptyOutDir: true, target: 'es2022', assetsInlineLimit: 0 },
  server: { host: '127.0.0.1', port: 5174, strictPort: true },
});
