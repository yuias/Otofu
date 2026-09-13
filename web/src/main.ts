import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { getLocale } from './paraglide/runtime.js';

// Screen readers and the browser's own text shaping read the page language.
document.documentElement.lang = getLocale();

export default mount(App, {
  target: document.getElementById('app')!,
});
