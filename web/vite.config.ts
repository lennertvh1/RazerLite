import {defineConfig} from 'vite';
import react from '@vitejs/plugin-react';
import {viteSingleFile} from 'vite-plugin-singlefile';

// Everything (JS, CSS, fonts) is inlined into one index.html that the .exe embeds.
export default defineConfig({
  plugins: [react(), viteSingleFile()],
  build: {assetsInlineLimit: 100_000_000, cssCodeSplit: false, chunkSizeWarningLimit: 5000},
});
