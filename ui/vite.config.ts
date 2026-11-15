import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fixture, sampleContent } from './dev/fixtures';
import { marketDetail, marketFixture } from './dev/market-fixtures';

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
