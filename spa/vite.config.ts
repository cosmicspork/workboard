import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// The fonts @tracon/ui brings are under the SIL Open Font License, which asks
// that its text travel with them. The build copies the font files beside the
// page, so it copies their licences too, into licenses/.
function fontLicences(): Plugin {
  const fonts = fileURLToPath(new URL('./node_modules/@tracon/ui/fonts/', import.meta.url));
  return {
    name: 'font-licences',
    apply: 'build',
    generateBundle() {
      const texts = readdirSync(fonts).filter((name) => name.endsWith('-OFL.txt'));
      if (texts.length === 0) this.error(`no font licence texts in ${fonts}`);
      for (const name of texts) {
        this.emitFile({ type: 'asset', fileName: `licenses/${name}`, source: readFileSync(fonts + name) });
      }
    }
  };
}

export default defineConfig({
  // Relative URLs, so the build works at / standalone and under Tracon's /t/<token>/ prefix.
  base: './',
  plugins: [svelte(), fontLicences()],
  build: { outDir: 'dist', emptyOutDir: true }
});
