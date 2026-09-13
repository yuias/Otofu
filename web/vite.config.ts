import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import wasm from 'vite-plugin-wasm';
import { paraglideVitePlugin } from '@inlang/paraglide-js';
import { fileURLToPath } from 'node:url';

// The fonts live in the repository's assets/, which fetch-assets.sh fills and
// git ignores. They are imported by URL rather than copied in, so there is one
// copy on disk and no step that can go stale.
const repository = fileURLToPath(new URL('..', import.meta.url));

export default defineConfig({
  plugins: [
    svelte(),
    wasm(),
    paraglideVitePlugin({
      project: './project.inlang',
      outdir: './src/paraglide',
      // Stored choice first, then the browser's; English where neither is offered.
      strategy: ['localStorage', 'preferredLanguage', 'baseLocale'],
    }),
  ],
  server: {
    fs: { allow: [repository] },
  },
  optimizeDeps: {
    // wasm-pack output ships its own ESM loader; let Vite skip pre-bundle.
    exclude: ['./src/wasm/otofu.js'],
  },
});
