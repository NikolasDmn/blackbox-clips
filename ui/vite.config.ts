import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// In dev, run `cargo run -p blackbox-server -- --port 7878 --no-ui` and open
// the printed `?t=` token on the Vite URL instead.
const core = 'http://127.0.0.1:7878';

export default defineConfig({
  plugins: [svelte()],
  build: { target: 'es2022' },
  server: { proxy: { '/api': core, '/media': core } },
});
