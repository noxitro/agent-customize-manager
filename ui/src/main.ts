import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';

// 開発サーバーでは ?theme=dark / ?theme=light で配色を確かめられる
if (import.meta.env.DEV) {
  const theme = new URLSearchParams(location.search).get('theme');
  if (theme === 'dark' || theme === 'light') document.documentElement.dataset.theme = theme;
}

const target = document.getElementById('app');
if (!target) throw new Error('#app not found');
export default mount(App, { target });
