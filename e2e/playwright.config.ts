import { defineConfig } from '@playwright/test';

// ブラウザはダウンロードせず、インストール済みの Chrome を使う。
// acm.exe は各テストが偽 HOME(ACM_HOME)で自分で起動する。
export default defineConfig({
  testDir: './tests',
  timeout: 60_000,
  workers: 1,
  reporter: [['list']],
  outputDir: '../e2e-artifacts',
  use: {
    channel: 'chrome',
    headless: true,
    viewport: { width: 1500, height: 900 },
    locale: 'ja-JP',
    trace: 'retain-on-failure',
  },
});
