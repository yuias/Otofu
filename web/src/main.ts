import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { getLocale } from './paraglide/runtime.js';
import { applyPaper, recallPaper } from './lib/paper';

// Screen readers and the browser's own text shaping read the page language.
document.documentElement.lang = getLocale();
// Before the first paint, so the page does not flash the default paper.
applyPaper(recallPaper());

export default mount(App, {
  target: document.getElementById('app')!,
});
