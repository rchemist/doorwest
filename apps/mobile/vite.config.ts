import { defineConfig } from 'vite';

// Tauri 앱은 정적 빌드(dist)를 앱 안에 넣어 쓴다.
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: process.env.TAURI_DEV_HOST || false },
  build: { target: 'es2022', outDir: 'dist', assetsInlineLimit: 0 },
});
