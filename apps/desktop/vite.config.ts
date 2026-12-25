import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { mkdirSync, cpSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Plugin } from 'vite';

// W0-A가 채우는 vendor(rhwp 편집기 SDK·studio 정적 파일)를 개발 서버와 빌드 결과에 잇는다.
// vendor가 아직 없으면 아무것도 하지 않고(빌드는 계속 성공), 있으면:
//   - 개발: /rhwp-editor/index.js 와 /studio/** 를 vendor에서 곧바로 내보낸다.
//   - 빌드: vendor/rhwp-studio/** 를 dist/studio/ 로, SDK를 dist/rhwp-editor/index.js 로 복사한다.
function rhwpVendor(): Plugin {
  const root = fileURLToPath(new URL('.', import.meta.url));
  const studioDir = join(root, 'vendor', 'rhwp-studio');
  const editorDir = join(root, 'vendor', 'rhwp-editor');
  const editorFile = join(editorDir, 'index.js');

  const mime = (p: string): string => {
    if (p.endsWith('.html')) return 'text/html; charset=utf-8';
    if (p.endsWith('.js') || p.endsWith('.mjs')) return 'text/javascript';
    if (p.endsWith('.css')) return 'text/css';
    if (p.endsWith('.json')) return 'application/json';
    if (p.endsWith('.svg')) return 'image/svg+xml';
    if (p.endsWith('.png')) return 'image/png';
    if (p.endsWith('.woff2')) return 'font/woff2';
    if (p.endsWith('.wasm')) return 'application/wasm';
    return 'application/octet-stream';
  };

  return {
    name: 'dw-rhwp-vendor',
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const url = (req.url ?? '').split('?')[0];
        const send = (p: string): void => {
          try {
            const body = readFileSync(p);
            res.setHeader('Content-Type', mime(p));
            res.end(body);
          } catch {
            res.statusCode = 500;
            res.end();
          }
        };
        if (url.startsWith('/rhwp-editor/') && existsSync(editorDir)) {
          const target = join(editorDir, url.slice('/rhwp-editor/'.length));
          if (!target.startsWith(editorDir)) return next();
          if (existsSync(target) && statSync(target).isFile()) return send(target);
        }
        if (url.startsWith('/studio/') && existsSync(studioDir)) {
          const target = join(studioDir, url.slice('/studio/'.length));
          if (!target.startsWith(studioDir)) return next();
          if (existsSync(target) && statSync(target).isFile()) return send(target);
        }
        next();
      });
    },
    closeBundle() {
      if (existsSync(studioDir)) {
        mkdirSync(join(root, 'dist'), { recursive: true });
        cpSync(studioDir, join(root, 'dist', 'studio'), { recursive: true });
      }
      if (existsSync(editorFile)) {
        mkdirSync(join(root, 'dist', 'rhwp-editor'), { recursive: true });
        cpSync(editorDir, join(root, 'dist', 'rhwp-editor'), { recursive: true });
      }
    },
  };
}

// 내보내기(src/rhwp-core.ts)는 studio의 wasm을 그대로 받아 쓴다. @rhwp/core 접착 코드의 기본
// wasm 주소를 지워 vite가 같은 파일을 한 벌 더 묶지 않게 한다.
function rhwpCore(): Plugin {
  const assets = fileURLToPath(new URL('vendor/rhwp-studio/assets/', import.meta.url));
  const wasm = existsSync(assets) ? readdirSync(assets).find((f) => /^rhwp_bg-.*\.wasm$/.test(f)) : undefined;
  return {
    name: 'dw-rhwp-core',
    config: () => ({
      define: { __RHWP_WASM__: JSON.stringify(wasm ? `/studio/assets/${wasm}` : '') },
      // 미리 묶기는 transform을 거치지 않는다.
      optimizeDeps: { exclude: ['@rhwp/core'] },
    }),
    transform(code, id) {
      if (!/rhwp-core[\\/]rhwp\.js$/.test(id.split('?')[0])) return null;
      return code.replace("new URL('rhwp_bg.wasm', import.meta.url)", 'undefined');
    },
  };
}

// Tauri 앱은 정적 빌드(dist)를 앱 안에 넣어 쓴다.
export default {
  clearScreen: false,
  server: { port: 1430, strictPort: true, host: process.env.TAURI_DEV_HOST || false },
  build: { target: 'es2022', outDir: 'dist' },
  plugins: [rhwpVendor(), rhwpCore()],
};
