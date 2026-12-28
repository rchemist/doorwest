// 고치기 도구(글자·표시·서명) 확인: 앱 빌드(dist)를 헤드리스 Chrome으로 띄우고 Tauri IPC를 메모리 목업으로 바꿔
// 합성 문서를 연 뒤 실제 화면을 눌러 본다. 저장된 바이트를 엔진으로 다시 읽어 결과를 확인한다.
// 사용: (cd apps/mobile && pnpm build) && NODE_PATH=~/.cache/dw-shots/node_modules node apps/mobile/fixtures/e2e-tools.mjs <출력폴더>
// playwright-core는 저장소 밖 캐시(assets/store/shots/make.sh와 같은 곳)를 쓴다.
import { createServer } from 'node:http';
import { readFileSync, writeFileSync, existsSync, mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const req = createRequire(import.meta.url);
const { chromium } = req('playwright-core');
const here = path.dirname(fileURLToPath(import.meta.url));
const app = path.resolve(here, '..');
const dist = path.join(app, 'dist');
const outDir = path.resolve(process.argv[2] ?? path.join(app, '.e2e-out'));
mkdirSync(outDir, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
// E2E_SHARD=k/n(0부터): 서로 독립인 시험 묶음을 n개로 나눠 k번째 몫만 한다. 없으면 전부.
const [shardNo, shardCount] = (process.env.E2E_SHARD ?? '0/1').split('/').map(Number);
let unit = 0;
const mine = () => unit++ % shardCount === shardNo;
const check = (name, ok, detail = '') => { results.push({ name, ok, detail }); console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`); };

// ── 엔진(Node): 시험 문서의 글자 자리 찾기와 저장본 확인 ──
globalThis.measureTextWidth = (font, text) => {
  const px = Number(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? 16);
  let w = 0;
  for (const ch of text) w += /[ᄀ-ᇿ㄰-㆏가-힯一-鿿□☑]/.test(ch) ? px : px * 0.55;
  return w;
};
const rh = await import(path.join(app, 'vendor/rhwp-core/rhwp.js'));
await rh.default({ module_or_path: readFileSync(path.join(app, 'vendor/rhwp-core/rhwp_bg.wasm')) });
const openHwp = (bytes) => new rh.HwpDocument(bytes);
function docText(d) {
  // 쪽 SVG의 글자를 모아 본다(문단·칸을 가리지 않는 간단한 확인).
  let s = '';
  for (let i = 0; i < d.pageCount(); i++) s += [...d.renderPageSvg(i).matchAll(/>([^<>]+)<\/text>/g)].map((m) => m[1]).join('');
  return s;
}

// ── dist 정적 서버 ──
const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.json': 'application/json', '.ttf': 'font/ttf', '.css': 'text/css', '.wasm': 'application/wasm', '.woff2': 'font/woff2', '.woff': 'font/woff', '.png': 'image/png', '.svg': 'image/svg+xml', '.pdf': 'application/pdf' };
const server = createServer((rq, rs) => {
  let p = decodeURIComponent(new URL(rq.url, 'http://x').pathname);
  if (p === '/') p = '/index.html';
  const f = path.join(dist, p);
  if (!f.startsWith(dist) || !existsSync(f)) { rs.writeHead(404); rs.end(); return; }
  rs.writeHead(200, { 'content-type': MIME[path.extname(f)] ?? 'application/octet-stream' });
  rs.end(readFileSync(f));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}/`;

function mockTauri(arg) {
  const docs = new Map();
  // 폴더 목: docs/<id>는 그대로 두고 메타의 folder만 옮긴다. folders.json 원자 쓰기 흉내.
  const folders = new Map();
  let folderSeq = 0;
  const thumbs = new Map();
  const trimName = (v) => String(v ?? '').trim();
  const dupName = (name, parent, skip) => [...folders.values()].some((f) => f.id !== skip
    && (f.parent ?? null) === (parent ?? null) && f.name.toLowerCase() === name.toLowerCase());
  const subIds = (id) => { const out = [id]; for (const f of folders.values()) if (f.parent === id) out.push(...subIds(f.id)); return out; };
  let docSeq = 0;
  let incoming = arg.incoming;
  const fromB64 = (b) => Uint8Array.from(atob(b), (c) => c.charCodeAt(0));
  const add = (name, bytes, source) => {
    const id = `d${++docSeq}`;
    const now = Date.now();
    const meta = { id, name, source, opened_at: now, modified_at: now, size: bytes.length, folder: null };
    docs.set(id, { meta, bytes });
    return meta;
  };
  for (const s of (arg.seedDocs ?? [])) add(s.name, fromB64(s.b64), 'picker');
  window.__savedB64 = () => { const d = [...docs.values()][0]; let s = ''; for (const b of d.bytes) s += String.fromCharCode(b); return btoa(s); };
  let cb = 1;
  const outFiles = new Map();
  const listeners = {};
  // AI 연결 목 네이티브: 키는 저장 묶음 안에만 두고 읽는 길(ai_config)은 hasKey만 돌려준다.
  // window.__aiMode: 'auth'면 대화가 auth 오류, 'empty'면 모델 목록이 빔. window.__aiDelay: 대화 응답 지연(ms).
  // arg.aiStore를 넘기면 연결된 상태로 시작한다(여기서 물어보기 단추 따위를 시험할 때).
  let aiStore = arg.aiStore ?? null;
  window.__outB64 = (p) => { const b = outFiles.get(p); if (!b) return null; let s = ''; for (const x of b) s += String.fromCharCode(x); return btoa(s); };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
    transformCallback(fn) { const id = cb++; window[`_${id}`] = fn; return id; },
    unregisterCallback() {},
    convertFileSrc: (p) => p,
    async invoke(cmd, a = {}) {
      switch (cmd) {
        case 'import_incoming': { if (!incoming) return null; const m = add(incoming.name, fromB64(incoming.b64), 'share'); incoming = null; return m; }
        case 'import_bytes': return add(a.name, fromB64(a.b64), 'picker');
        case 'list_docs': return [...docs.values()].map((d) => d.meta);
        case 'read_doc': { const b = docs.get(a.id).bytes; return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
        case 'save_doc': docs.get(a.id).bytes = fromB64(a.b64); return `/docs/${a.id}`;
        case 'delete_doc': docs.delete(a.id); return null;
        case 'set_favorite': { const d = docs.get(a.id); if (d) d.meta.favorite = a.on; return null; }
        case 'ios_app_on_mac': return !!arg.onMac;
        case 'list_folders': return [...folders.values()];
        case 'create_folder': {
          const name = trimName(a.name);
          if (!name) throw { kind: 'name_empty' };
          if ([...name].length > 40) throw { kind: 'name_too_long' };
          if ((a.parent ?? null) !== null && !folders.has(a.parent)) throw { kind: 'not_found' };
          if (dupName(name, a.parent ?? null, null)) throw { kind: 'name_taken' };
          const f = { id: `f${++folderSeq}`, name, parent: a.parent ?? null, created_at: Date.now() };
          folders.set(f.id, f);
          return f;
        }
        case 'rename_folder': {
          const f = folders.get(a.id);
          if (!f) throw { kind: 'not_found' };
          const name = trimName(a.name);
          if (!name) throw { kind: 'name_empty' };
          if ([...name].length > 40) throw { kind: 'name_too_long' };
          if (dupName(name, f.parent, a.id)) throw { kind: 'name_taken' };
          f.name = name;
          return null;
        }
        case 'move_folders': {
          const parent = a.parent ?? null;
          if (parent !== null && !folders.has(parent)) throw { kind: 'not_found' };
          for (const id of a.ids) {
            const f = folders.get(id);
            if (!f) throw { kind: 'not_found' };
            let cur = parent;
            while (cur !== null) { if (cur === id) throw { kind: 'cycle' }; cur = folders.get(cur)?.parent ?? null; }
            if (dupName(f.name, parent, id)) throw { kind: 'name_taken' };
          }
          for (const id of a.ids) folders.get(id).parent = parent;
          return null;
        }
        case 'delete_folder': {
          const f = folders.get(a.id);
          if (!f) throw { kind: 'not_found' };
          if (a.withDocs) {
            const gone = new Set(subIds(a.id));
            for (const [did, d] of docs) if (d.meta.folder != null && gone.has(d.meta.folder)) docs.delete(did);
            for (const id of gone) folders.delete(id);
          } else {
            const parent = f.parent ?? null;
            for (const [, d] of docs) if (d.meta.folder === a.id) d.meta.folder = parent;
            for (const x of folders.values()) if (x.parent === a.id) x.parent = parent;
            folders.delete(a.id);
          }
          return null;
        }
        case 'move_docs': {
          const folder = a.folder ?? null;
          if (folder !== null && !folders.has(folder)) throw { kind: 'not_found' };
          for (const id of a.ids) if (!docs.has(id)) throw { kind: 'not_found' };
          for (const id of a.ids) docs.get(id).meta.folder = folder;
          return null;
        }
        case 'save_thumb': { const d = docs.get(a.id); if (!d) throw { kind: 'not_found' }; thumbs.set(a.id, a.b64); d.meta.thumb = Date.now(); return null; }
        case 'read_thumb': return thumbs.get(a.id) ?? null;
        case 'dw_test_clear_thumbs': thumbs.clear(); for (const d of docs.values()) d.meta.thumb = 0; return null; // 시험 전용: 썸네일 없는 상태로
        case 'share_copy': window.__sharedCopy = (window.__sharedCopy ?? 0) + 1; return `/share/${a.id}`;
        case 'share_bytes': { await new Promise((r) => setTimeout(r, 20)); window.__sharedB64 = a.b64; window.__sharedName = a.name; const p = `/out/${a.name}`; outFiles.clear(); outFiles.set(p, fromB64(a.b64)); return p; } // 기기처럼 파일 쓰기는 이벤트 처리 뒤에 끝난다
        case 'out_read': { const b = outFiles.get(a.path); if (!b) throw new Error('no such out file'); return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
        case 'print_doc': {
          window.__printText = document.getElementById('print-root')?.textContent ?? '';
          if (a.hold && arg.nativePdfB64) {
            // 기기 쪽이 만든 PDF를 흉내 낸다: out/에 쓰고 print-progress(finished, path)로 알린다(공유는 하지 않는다).
            const p = `/out/${a.title}.pdf`;
            outFiles.clear(); outFiles.set(p, fromB64(arg.nativePdfB64));
            window.__heldPrint = (window.__heldPrint ?? 0) + 1;
            setTimeout(() => { for (const id of listeners['print-progress'] ?? []) window[`_${id}`]?.({ event: 'print-progress', id: 0, payload: { done: 1, total: 1, finished: true, ok: true, cancelled: false, path: p } }); }, 50);
          }
          return true;
        }
        case 'plugin:event|listen': (listeners[a.event] ??= []).push(a.handler); return a.handler;
        case 'share_text': await new Promise((r) => setTimeout(r, 20)); window.__sharedText = a.text; window.__sharedTexts = (window.__sharedTexts ?? 0) + 1; return true;
        case 'share_file': {
          window.__sharedPath = a.path;
          window.__sharedFiles = (window.__sharedFiles ?? 0) + 1;
          // 이름·종류도 남긴다: AI 넘기기 "파일로"가 .pdf 이름으로 부르는지 본다(share.ts와 같은 근거).
          const n = String(a.path).split('/').pop() ?? '';
          window.__sharedName = n;
          window.__sharedMime = /\.pdf$/i.test(n) ? 'application/pdf' : (/\.ics$/i.test(n) ? 'text/calendar' : 'application/octet-stream');
          return true;
        }
        case 'request_review': return true;
        case 'doc_edited': return true;
        case 'ai_save': aiStore = { provider: a.provider, format: a.format, baseUrl: a.baseUrl, model: a.model, hasKey: true }; return { ok: true };
        case 'ai_config': return { ok: true, config: aiStore };
        case 'ai_clear': aiStore = null; return { ok: true };
        case 'ai_models': {
          window.__aiModelsCalls = (window.__aiModelsCalls ?? 0) + 1;
          if (!aiStore) return { ok: false, error: { kind: 'config' } };
          if (window.__aiMode === 'empty') return { ok: true, models: [] };
          return { ok: true, models: ['mock-model-a', 'mock-model-b'] };
        }
        // 저장 없이 시험(연결 확인): 저장된 연결(aiStore)은 건드리지 않는다.
        case 'ai_models_test': {
          window.__aiModelsCalls = (window.__aiModelsCalls ?? 0) + 1;
          if (!a.baseUrl) return { ok: false, error: { kind: 'config' } };
          if (window.__aiMode === 'auth') return { ok: false, error: { kind: 'auth' } };
          if (window.__aiMode === 'empty') return { ok: true, models: [] };
          return { ok: true, models: ['mock-model-a', 'mock-model-b'] };
        }
        case 'ai_chat': {
          window.__aiSent = a.messages?.[0]?.content ?? null;
          window.__aiChatCalls = (window.__aiChatCalls ?? 0) + 1;
          await new Promise((r) => setTimeout(r, window.__aiDelay ?? 0));
          if (window.__aiMode === 'auth') return { ok: false, error: { kind: 'auth' } };
          // 파일 첨부: 시험이 window.__aiPdfB64 = {[path]: b64}로 바이트를 주고
          // window.__aiFail = 'file_unsupported'|'file_too_big'|'network'로 실패를 강제한다.
          // 진짜 네이티브와 같은 엄격함: 경로 필수·PDF만, 20MB 초과는 올리지 않는다.
          // window.__aiAttachment = {name, size} (첨부 없을 때 null).
          const att = a.attachment ?? null;
          if (att) {
            if (!att.path || !/\.pdf$/i.test(att.name ?? '')) return { ok: false, error: { kind: 'config' } };
            const b64 = window.__aiPdfB64?.[att.path];
            const size = b64 ? Math.floor(b64.length * 3 / 4) : 0;
            window.__aiAttachment = { name: att.name, size };
            if (size > 20 * 1024 * 1024) return { ok: false, error: { kind: 'file_too_big' } };
            if (window.__aiFail === 'file_unsupported') return { ok: false, error: { kind: 'file_unsupported' } };
            if (window.__aiFail === 'file_too_big') return { ok: false, error: { kind: 'file_too_big' } };
            if (window.__aiFail === 'network') return { ok: false, error: { kind: 'network' } };
            return { ok: true, text: `MOCK ANSWER FILE (${att.name}, ${size} bytes)` };
          }
          window.__aiAttachment = null;
          // file_* 종류는 첨부 호출에서만 나온다(네이티브 분류와 같다) — 첨부 없으면 무시.
          if (window.__aiFail === 'network') return { ok: false, error: { kind: 'network' } };
          return { ok: true, text: `MOCK ANSWER (${String(window.__aiSent ?? '').length} chars)` };
        }
        // 종이 스캔 목 네이티브: 촬영은 scan_document가 arg.scanPaths(기본 3장)를 돌려주고,
        // JPEG 바이트는 시험이 window.__scanJpegs = {[경로]: b64}로 준비한다. 임시 파일 청소는 센다.
        case 'scan_document': return { supported: true, paths: arg.paths ?? ['/tmp/dw-scan-1.jpg', '/tmp/dw-scan-2.jpg', '/tmp/dw-scan-3.jpg'] };
        case 'scan_read': { const b64 = window.__scanJpegs?.[a.path]; if (!b64) throw new Error(`no such scan jpeg: ${a.path}`); const b = fromB64(b64); return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
        case 'scan_clean': window.__scanCleaned = (window.__scanCleaned ?? 0) + 1; return null;
        // 자체 촬영 목: 원근 자르기는 quad가 있으면 .crop.jpg 경로(바이트는 시험이 __scanJpegs에 준비), 없으면 사진 그대로.
        // 같은 사진을 다시 자르면(모서리 고치기) 진짜와 같이 새 경로를 돌려준다(.crop2.jpg, .crop3.jpg, …).
        // 윤곽 찾기(scan_detect)는 시험이 window.__detectQuad로 준비한 사각형(없으면 null)을 돌려준다.
        case 'scan_crop': {
          window.__cropCalls = window.__cropCalls ?? [];
          window.__cropCalls.push([a.path, a.quad ?? null]);
          if (!a.quad) return a.path;
          const seqs = (window.__cropSeq = window.__cropSeq ?? {});
          seqs[a.path] = (seqs[a.path] ?? 0) + 1;
          const stem = String(a.path).replace(/\.jpg$/, '');
          return seqs[a.path] === 1 ? `${stem}.crop.jpg` : `${stem}.crop${seqs[a.path]}.jpg`;
        }
        // 책 두 쪽 목: 펼침 사진을 접힘에서 가른 왼쪽·오른쪽 경로(반쪽 JPEG 바이트는
        // 시험이 __scanJpegs에 준비). __splitFail이 참이면 깨진 입력처럼 null을 돌려준다(실패 경로).
        case 'scan_split': {
          window.__splitCalls = window.__splitCalls ?? [];
          window.__splitCalls.push(a.path);
          if (window.__splitFail) return null;
          const splitStem = String(a.path).replace(/\.jpg$/, '');
          return [`${splitStem}-L.jpg`, `${splitStem}-R.jpg`];
        }
        case 'scan_detect': {
          window.__detectCalls = (window.__detectCalls ?? 0) + 1;
          return window.__detectQuad ?? null;
        }
        case 'open_app_settings': window.__appSettingsOpened = (window.__appSettingsOpened ?? 0) + 1; return null;
        default: return null;
      }
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  try { localStorage.setItem('dw.onboarded', '1'); } catch { /* 없음 */ }
}

const browser = await chromium.launch({ channel: 'chrome', headless: true });
async function openWith(file, extra = {}) {
  const ctx = await browser.newContext({ viewport: { width: extra.width ?? 430, height: 932 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, locale: extra.locale ?? 'ko-KR',
    userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148' });
  // 홈 시험용 추가 문서: init 스크립트에서 바로 심는다(나중에 넣고 다시 읽으면 목이 비워진다).
  const seedDocs = (extra.extraDocs ?? []).map((f) => ({ name: f.split('/').pop(), b64: readFileSync(path.resolve(here, f)).toString('base64') }));
  await ctx.addInitScript(mockTauri, { ...extra, seedDocs, incoming: extra.noDoc ? null : { name: extra.asName ?? file, b64: readFileSync(path.resolve(here, extra.from ?? file)).toString('base64') } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => check(`no page error (${file})`, false, e.message));
  await page.goto(base);
  if (extra.home) { await page.waitForSelector('#home:not([hidden])', { timeout: 30000 }); await sleep(500); return { ctx, page }; }
  await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
  await sleep(2500);
  return { ctx, page };
}
const shot = (page, name) => page.screenshot({ path: path.join(outDir, `${name}.png`) });
async function tapPage(page, fx, fy, idx = 0) {
  const r = await page.locator('.page').nth(idx).boundingBox();
  await page.mouse.click(r.x + r.width * fx, r.y + r.height * fy);
}

// ── 두 줄 단추(번역 글이 접혀도 어색하지 않게): 요약 패널·확인 시트·읽기 줄·고치기 도구·쪽 정리 화면을
//    320·360px × --fs 1·1.3 × de·fr·es·pt·vi로 재고 쪽 화면을 남긴다. E2E_WRAP_ONLY=1이면 이것만 한다.
//    E2E_WRAP_TAG로 스크린샷 이름 앞을 바꾼다(고치기 전후 비교용). ──
async function wrapSuite() {
  const tagPrefix = process.env.E2E_WRAP_TAG ?? 'after';
  const MEASURE = (sel) => {
    const els = [...document.querySelectorAll(sel)].filter((e) => e.getClientRects().length && e.getBoundingClientRect().width > 0);
    const bad = [];
    for (const e of els) {
      const r = e.getBoundingClientRect();
      const name = `${e.dataset.act ?? e.className ?? e.tagName}`.slice(0, 24);
      if (e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1) bad.push(`overflow ${name} ${e.scrollWidth}x${e.scrollHeight}>${e.clientWidth}x${e.clientHeight}`);
      if (!e.closest('.toolbar') && (r.right > window.innerWidth + 0.5 || r.left < -0.5)) bad.push(`offscreen ${name}`);
      let top = Infinity, bottom = -Infinity;
      const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
      for (let n = w.nextNode(); n; n = w.nextNode()) {
        if (!n.textContent.trim()) continue;
        const rg = document.createRange(); rg.selectNodeContents(n);
        for (const q of rg.getClientRects()) { top = Math.min(top, q.top); bottom = Math.max(bottom, q.bottom); }
      }
      if (top !== Infinity) {
        const gt = top - r.top, gb = r.bottom - bottom;
        if (gt < 4 || gb < 4) bad.push(`edge ${name} top ${gt.toFixed(1)} bottom ${gb.toFixed(1)}`);
      }
    }
    // 같은 부모 안에서 같은 줄에 있는 단추는 높이가 같다
    const byParent = new Map();
    for (const e of els) { const k = e.parentElement; (byParent.get(k) ?? byParent.set(k, []).get(k)).push(e); }
    for (const list of byParent.values()) {
      const rows = new Map();
      for (const e of list) { const r = e.getBoundingClientRect(); const k = Math.round(r.top / 4); (rows.get(k) ?? rows.set(k, []).get(k)).push(r.height); }
      for (const hs of rows.values()) if (hs.length > 1 && Math.max(...hs) - Math.min(...hs) > 1) bad.push(`unequal heights ${hs.map((h) => h.toFixed(1)).join('/')}`);
    }
    return { n: els.length, bad };
  };
  // 윗줄: 제목·부제가 한 줄씩이고 단추와 겹치지 않는다.
  const TOPBAR = () => {
    const bar = document.querySelector('#viewer .topbar');
    const bad = [];
    const btns = [...bar.querySelectorAll('button')].filter((b) => b.getClientRects().length);
    for (const id of ['doc-name', 'doc-status']) {
      const el = document.getElementById(id);
      if (!el || !el.textContent.trim()) continue;
      const lh = parseFloat(getComputedStyle(el).lineHeight) || parseFloat(getComputedStyle(el).fontSize) * 1.3;
      const r = el.getBoundingClientRect();
      if (r.height > lh * 1.3) bad.push(`${id} wraps (${r.height.toFixed(0)}px)`);
      for (const b of btns) { const q = b.getBoundingClientRect(); if (r.left < q.right - 0.5 && r.right > q.left + 0.5 && r.top < q.bottom - 0.5 && r.bottom > q.top + 0.5) bad.push(`${id} overlaps ${b.id}`); }
      const br = bar.getBoundingClientRect();
      if (r.left < br.left - 0.5 || r.right > br.right + 0.5) bad.push(`${id} outside bar`);
    }
    return { n: 1, bad };
  };
  // 고치기 도구 글: 낱말 중간 하이픈 없음, 최대 두 줄.
  const TOOLLABELS = () => {
    const bad = [];
    const tools = [...document.querySelectorAll('.toolbar .tool')].filter((e) => e.getClientRects().length);
    for (const e of tools) {
      if (getComputedStyle(e).hyphens !== 'manual' && getComputedStyle(e).hyphens !== 'none') bad.push(`hyphens ${getComputedStyle(e).hyphens}`);
      const tops = new Set();
      const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
      for (let n = w.nextNode(); n; n = w.nextNode()) { if (!n.textContent.trim()) continue; const rg = document.createRange(); rg.selectNodeContents(n); for (const q of rg.getClientRects()) tops.add(Math.round(q.top / 3)); }
      if (tops.size > 2) bad.push(`${e.textContent.trim().slice(0, 18)} ${tops.size} lines`);
    }
    return { n: tools.length, bad };
  };
  // 요약 단추 줄: 한 줄이거나(셋의 위가 같음) 1+2(주 단추가 가로 전체, 나머지 둘 같은 폭).
  const SUMLAYOUT = () => {
    const box = document.querySelector('#ai-sum-panel .ai-sum-actions').getBoundingClientRect();
    const [a, b, c] = ['sum-again', 'sum-share', 'sum-copy'].map((k) => document.querySelector(`#ai-sum-panel [data-act="${k}"]`).getBoundingClientRect());
    const bad = [];
    const oneRow = Math.abs(a.top - b.top) < 2 && Math.abs(b.top - c.top) < 2;
    if (!oneRow) {
      const full = a.width >= box.width - 40; // 안쪽 여백(16px×2) 감안
      const secondRow = Math.abs(b.top - c.top) < 2 && b.top > a.bottom - 1;
      const equal = Math.abs(b.width - c.width) < 1.5;
      if (!(full && secondRow && equal)) bad.push(`layout not 1 row or 1+2: again ${a.width.toFixed(0)}, share ${b.width.toFixed(0)}, copy ${c.width.toFixed(0)}`);
    }
    return { n: 3, bad };
  };
  // 도구 막대가 평소 글자 크기에서 스크롤 없이 모두 막대 안에 들어간다. 윗줄 파일 이름이 들어갈 만하면 다 보인다.
  const TOOLFIT = () => {
    const bar = document.querySelector('.toolbar');
    const bad = [];
    if (bar.scrollWidth > bar.clientWidth + 1) bad.push(`toolbar scrolls ${bar.scrollWidth}>${bar.clientWidth}`);
    const b = bar.getBoundingClientRect();
    for (const t of bar.querySelectorAll('.tool')) { const r = t.getBoundingClientRect(); if (r.left < b.left - 0.5 || r.right > b.right + 0.5) bad.push(`${t.textContent.trim().slice(0, 12)} cut`); }
    const nm = document.getElementById('doc-name');
    if (nm.scrollWidth > nm.clientWidth + 0.5) bad.push(`file name ellipsized ${nm.scrollWidth}>${nm.clientWidth}`);
    return { n: 1, bad };
  };
  const setFs = async (page, fs) => { await page.evaluate((v) => document.documentElement.style.setProperty('--fs', String(v)), fs); await sleep(250); };
  const SETS = [['ko-KR', 'ko'], ['en-US', 'en'], ['de-DE', 'de'], ['fr-FR', 'fr'], ['es-ES', 'es'], ['pt-BR', 'pt'], ['vi-VN', 'vi']];
  for (const width of (process.env.E2E_WRAP_W ?? '320,360,390').split(',').map(Number)) {
    for (const [tag, lang] of SETS.filter(([, l]) => !process.env.E2E_WRAP_LANGS || process.env.E2E_WRAP_LANGS.split(',').includes(l))) {
      if (!mine()) continue;
      const label = (area, fs) => `${area} @${width} --fs ${fs} (${lang})`;
      const snap = async (page, area, sel, expect, extras = []) => {
        for (const fs of [1, 1.3]) {
          await setFs(page, fs);
          const m = await page.evaluate(MEASURE, sel);
          for (const ex of extras) { const x = await page.evaluate(ex); m.bad.push(...x.bad); }
          check(`wrap: ${label(area, fs)} no overflow, >=4px edge, equal row heights`, m.n >= expect && m.bad.length === 0, `${m.n} buttons ${m.bad.join('; ')}`);
          await shot(page, `${tagPrefix}-${area}-${width}-fs${fs === 1 ? '10' : '13'}-${lang}`);
        }
      };
      // 문서 화면: 읽기 줄 → 요약 확인 시트 → 요약 패널 → 고치기 도구
      {
        const { ctx, page } = await openWith('pii-form.hwp', { width, locale: tag, aiStore: { provider: 'openai', format: 'openai', baseUrl: '', model: 'mock-model-a', hasKey: true } });
        await snap(page, 'topbar-view', '#viewer .topbar button', 1, [TOPBAR]);
        await page.click('#btn-reader');
        await page.waitForSelector('#reader:not([hidden])', { timeout: 15000 });
        await page.waitForSelector('#ai-sum-tab:not([hidden])', { timeout: 10000 });
        await snap(page, 'reader-bar', '#reader .rd-bar button, #reader .rd-voice button', 1, [TOPBAR]);
        await setFs(page, 1);
        await page.click('#ai-sum-tab');
        await page.waitForSelector('#sheet [data-act="send"]', { timeout: 15000 });
        await snap(page, 'confirm-sheet', '#sheet button:not(.grab)', 2);
        await setFs(page, 1);
        await page.click('#sheet [data-act="send"]');
        await page.waitForSelector('#ai-sum-panel.open', { timeout: 15000 });
        await sleep(300);
        await snap(page, 'ai-summary', '#ai-sum-panel .ai-sum-btn', 2, [SUMLAYOUT]);
        await setFs(page, 1);
        await page.click('#ai-sum-panel [data-act="sum-close"]');
        await page.click('#btn-reader');
        await page.waitForSelector('#viewer:not([hidden])');
        await page.click('#btn-edit');
        await page.waitForSelector('.toolbar .tool', { state: 'visible', timeout: 10000 });
        await snap(page, 'edit-tools', '.toolbar .tool', 2, [TOOLLABELS, TOPBAR]);
        if ((lang === 'ko' || lang === 'en') && width >= 360) {
          await setFs(page, 1);
          const f = await page.evaluate(TOOLFIT);
          check(`wrap: edit tools all inside the bar, no scroll, file name whole @${width} --fs 1 (${lang})`, f.bad.length === 0, f.bad.join('; '));
        }
        await ctx.close();
      }
      // 쪽 정리 화면과 버릴지 묻는 시트
      {
        const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true, width, locale: tag });
        await page.evaluate(() => {
          const c = document.createElement('canvas'); c.width = 300; c.height = 400;
          const g = c.getContext('2d'); g.fillStyle = '#3366cc'; g.fillRect(0, 0, 300, 400);
          const b64 = c.toDataURL('image/jpeg', 0.9).split(',')[1];
          window.__scanJpegs = { '/tmp/dw-scan-1.jpg': b64, '/tmp/dw-scan-2.jpg': b64, '/tmp/dw-scan-3.jpg': b64 };
          window.__dwScanNative = { ocrPage: async () => [], dewarpPage: async () => null, preciseModelStatus: async () => ({ installed: false, bytes: 0 }), preciseModelDownload: async () => false, preciseModelDelete: async () => {} };
        });
        await page.click('#btn-open');
        await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
        await page.click('[data-act="scan"]');
        await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
        await page.click('.scanrv-switch');
        await page.waitForSelector('.scanrv-switch-box:checked');
        // 정밀 펴기 파일이 없는 목이므로 받기 시트가 뜬다 — [취소]로 스위치를 끄고 둔다
        await page.waitForSelector('.scanrv-dl:not([hidden])');
        await page.click('.scanrv-dl [data-act="cancel"]');
        await page.locator('.scanrv-dl').waitFor({ state: 'hidden', timeout: 5000 });
        await page.waitForFunction(() => !document.querySelector('.dw-progress'), null, { timeout: 15000 });
        await snap(page, 'scan-review', '.scanrv-bar button, .scanrv-ops button', 10);
        await setFs(page, 1);
        await page.click('.scanrv-cancel');
        await page.waitForSelector('.scanrv-sheet:not([hidden])');
        await snap(page, 'scan-sheet', '.scanrv-sheet:not([hidden]) button', 2);
        await ctx.close();
      }
    }
  }
}
// ── Mac에서 켠 폰 앱: PC용 안내는 Mac에서만 뜨고, 받기는 언어에 맞는 홈페이지를 열고, 닫으면 다시 안 뜬다 ──
async function macNoticeSuite() {
  const shown = (page) => page.locator('#mac-notice').isVisible();
  if (mine()) {
    const { ctx, page } = await openWith('phone', { noDoc: true, home: true });
    check('mac notice: hidden on a phone', !(await shown(page)));
    await ctx.close();
  }
  for (const [locale, url] of [['ko-KR', 'https://rchemist.io/doorwest'], ['de-DE', 'https://rchemist.io/doorwest/en']]) {
    if (!mine()) continue;
    const { ctx, page } = await openWith(`mac ${locale}`, { noDoc: true, home: true, onMac: true, locale, width: locale === 'ko-KR' ? 1024 : 430 });
    check(`mac notice ${locale}: shown on a Mac`, await shown(page));
    await shot(page, `mac-notice-${locale}`);
    await page.evaluate(() => {
      const real = window.__TAURI_INTERNALS__.invoke;
      window.__opened = [];
      window.__TAURI_INTERNALS__.invoke = (cmd, a) => { if (cmd === 'plugin:opener|open_url') window.__opened.push(a.url); return real(cmd, a); };
    });
    await page.click('#mac-notice [data-act="get"]');
    await page.waitForFunction(() => window.__opened.length > 0);
    check(`mac notice ${locale}: opens the website`, (await page.evaluate(() => window.__opened[0])) === url);
    await page.click('#mac-notice [data-act="close"]');
    check(`mac notice ${locale}: closes`, !(await shown(page)));
    await page.reload();
    await page.waitForSelector('#home:not([hidden])', { timeout: 30000 });
    await sleep(500);
    check(`mac notice ${locale}: stays closed`, !(await shown(page)));
    await ctx.close();
  }
}
if (process.env.E2E_MACNOTICE_ONLY) {
  await macNoticeSuite();
  await browser.close(); server.closeAllConnections(); server.close();
  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length}/${results.length} passed`);
  process.exit(failed.length ? 1 : 0);
}
if (process.env.E2E_WRAP_ONLY) {
  await wrapSuite();
  await browser.close(); server.closeAllConnections(); server.close();
  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length}/${results.length} passed`);
  process.exit(failed.length ? 1 : 0);
}

// ── 외국어 화면 확인(E2E_EN_SMOKE=1이면 이것만 하고 끝낸다): 지원 언어마다 보기·고치기 화면의 글자에 한글이 없어야 한다 ──
if (process.env.E2E_EN_SMOKE) {
  const visibleHangul = (page) => page.evaluate(() => {
    const out = [];
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const el = n.parentElement;
      if (!el || el.closest('.page, svg, [lang="ko"]') || !el.getClientRects().length) continue;
      if (/[가-힣]/.test(n.textContent)) out.push(n.textContent.trim().slice(0, 40));
    }
    for (const el of document.querySelectorAll('[aria-label]')) if (/[가-힣]/.test(el.getAttribute('aria-label')) && el.getClientRects().length && !el.closest('[lang="ko"]')) out.push('aria:' + el.getAttribute('aria-label'));
    return out;
  });
  // 기기 언어 태그 → 앱이 고를 언어(html lang)
  const LOCALES = [['en-US', 'en'], ['ja-JP', 'ja'], ['zh-CN', 'zh-Hans'], ['zh-TW', 'zh-Hant'], ['es-ES', 'es'], ['fr-FR', 'fr'], ['de-DE', 'de'], ['pt-BR', 'pt'], ['vi-VN', 'vi']];
  for (const [tag, want] of LOCALES) {
    const { ctx, page } = await openWith('consent-checkbox.hwp', { locale: tag });
    check(`${tag}: html lang ${want}`, (await page.evaluate(() => document.documentElement.lang)) === want);
    await shot(page, `${want}-viewer`);
    let left = await visibleHangul(page);
    check(`${tag}: viewer has no Hangul UI text`, left.length === 0, left.join(' / '));
    await page.click('#btn-edit');
    await sleep(1200);
    await shot(page, `${want}-edit`);
    left = await visibleHangul(page);
    check(`${tag}: edit mode has no Hangul UI text`, left.length === 0, left.join(' / '));
    await ctx.close();
  }
  const failed = results.filter((r) => !r.ok).length;
  console.log(`\n${results.length - failed}/${results.length} passed`);
  await browser.close(); server.closeAllConnections(); server.close();
  process.exit(failed ? 1 : 0);
}

async function savedBytes(page) { return Buffer.from(await page.evaluate(() => window.__savedB64()), 'base64'); }

// ── HWP: 표시 도구 ──
if (mine()) {
  const src = readFileSync(path.join(here, 'consent-checkbox.hwp'));
  const d = openHwp(src);
  const info = JSON.parse(d.getPageInfo(0));
  const svg = d.renderPageSvg(0);
  // 첫 □ 글자(본문 "□ 동의함")와 셋째 □(가족 동반 여행) 자리
  const boxes = [...svg.matchAll(/<text[^>]*x="([\d.]+)"[^>]*y="([\d.]+)"[^>]*>□<\/text>/g)].map((m) => ({ x: +m[1], y: +m[2] }));
  check('fixture has □ glyphs', boxes.length >= 3, `${boxes.length}`);
  const W = info.width, H = info.height;
  const { ctx, page } = await openWith('consent-checkbox.hwp');
  await page.click('#btn-edit');
  await sleep(400);
  check('toolbar visible in edit', await page.locator('#toolbar').isVisible());
  check('text tool selected first', (await page.getAttribute('[data-tool="text"]', 'aria-pressed')) === 'true');
  await page.click('[data-tool="mark"]');
  await sleep(200);
  await shot(page, 'hwp-1-tool-mark');
  const em = 10;
  await tapPage(page, (boxes[0].x + em * 0.5) / W, (boxes[0].y - em * 0.4) / H);
  await sleep(700);
  await shot(page, 'hwp-2-checked');
  // 빈 자리에 ✓ 그림
  await tapPage(page, 0.75, 0.62);
  await sleep(900);
  await tapPage(page, 0.5, 0.95); // 고르기 풀기
  await sleep(300);
  // 날짜: 표시 다시 눌러 시트 → 오늘 날짜
  await page.click('[data-tool="mark"]');
  await page.waitForSelector('[data-kind="date"]');
  await shot(page, 'hwp-3-mark-sheet');
  await page.click('[data-kind="date"]');
  await sleep(300);
  // "보호자 성명:" 줄 뒤쪽(빈 자리)에 날짜
  await tapPage(page, 0.6, (boxes[0].y - 3 * em * 1.6) / H);
  await sleep(700);
  await shot(page, 'hwp-4-date');
  // 되돌리기 한 번 → 날짜만 빠진다
  await page.click('#btn-undo');
  await sleep(700);
  await page.click('#btn-redo');
  await sleep(700);
  await page.click('#btn-done');
  await sleep(1500);
  const saved = openHwp(await savedBytes(page));
  const txt = docText(saved);
  check('□ toggled to ▣ in saved HWP', txt.includes('▣'), txt.match(/.{0,6}▣.{0,6}/)?.[0] ?? '');
  const today = new Date();
  const date = `${today.getFullYear()}. ${today.getMonth() + 1}. ${today.getDate()}.`;
  check('date text in saved HWP', txt.replace(/\s/g, '').includes(date.replace(/\s/g, '')), date);
  const guardian = saved.getTextRange(0, 3, 0, saved.getParagraphLength(0, 3));
  check('date not glued to previous glyph', !/\)2026/.test(guardian), guardian);
  await shot(page, 'hwp-5-saved');
  // 공유 시트의 파일 이름 칸(고친 문서 + 내 이름 → 이름 붙임)
  await page.evaluate(() => localStorage.setItem('dw.myinfo.v1', JSON.stringify({ name: '김새솔' })));
  await page.click('#btn-share');
  await page.waitForSelector('#send-name');
  const sendName = await page.inputValue('#send-name');
  check('share sheet suggests tidy name', sendName === 'consent-checkbox' || sendName === 'consent-checkbox_김새솔', sendName);
  check('share sheet offers PDF for HWP', (await page.locator('[data-act="pdf"]').count()) === 1);
  await shot(page, 'hwp-6-share');
  await ctx.close();
}

// ── HWP: 한 번에 채우기 ──
if (mine()) {
  const { ctx, page } = await openWith('field-trip-form.hwp');
  await page.evaluate(() => localStorage.setItem('dw.myinfo.v2', JSON.stringify({ people: [
    { id: 'me', relation: 'me', fields: { name: '김도어', phone: '010-1111-2222' } },
    { id: 'c1', relation: 'child', fields: { name: '김하늘', school: '새솔초', grade: '3', klass: '2', number: '7' } },
  ] })));
  await page.click('#btn-edit');
  await sleep(600);
  const banner = page.locator('#fill-banner');
  check('fill banner shown for field-trip form', await banner.isVisible(), await banner.textContent());
  await shot(page, 'fill-1-banner');
  await banner.click();
  await page.waitForSelector('#fa-go');
  await shot(page, 'fill-2-sheet');
  await page.click('#fa-go');
  await sleep(800);
  await shot(page, 'fill-3-filled');
  await page.click('#btn-done');
  await sleep(1500);
  const txt = docText(openHwp(await savedBytes(page)));
  check('student name filled in saved HWP', txt.includes('김하늘'), '');
  check('guardian name filled in saved HWP', txt.includes('김도어'), '');
  await ctx.close();
}

// ── HWP: 한 번에 채우기 — 아이가 없으면 학생 칸은 처음에 꺼 둔다(부모 이름이 학생 칸에 들어가지 않게) ──
if (mine()) {
  const { ctx, page } = await openWith('field-trip-form.hwp');
  await page.evaluate(() => localStorage.setItem('dw.myinfo.v2', JSON.stringify({ people: [
    { id: 'me', relation: 'me', fields: { name: '김도어', phone: '01011112222', birth: '19800210' } },
  ] })));
  await page.click('#btn-edit');
  await sleep(600);
  await page.locator('#fill-banner').click();
  await page.waitForSelector('#fa-go');
  const sheet = (await page.textContent('#sheet')) ?? '';
  check('no child: student rows start off with an add-a-child hint', sheet.includes('아이 정보가 없어요'), sheet.slice(0, 120));
  await page.click('#fa-go');
  await sleep(800);
  await page.click('#btn-done');
  await sleep(1500);
  const txt = docText(openHwp(await savedBytes(page)));
  check('no child: parent name only once (guardian), not in student rows', txt.split('김도어').length - 1 === 1, '');
  check('digits-only phone goes in as 010-1111-2222', txt.includes('010-1111-2222'), '');
  check('student birth not filled from the parent', !txt.includes('1980. 02. 10.'), '');
  await ctx.close();
}

// ── HWP: 이름 도장 ──
if (mine()) {
  const { ctx, page } = await openWith('field-trip-form.hwp');
  await page.evaluate(() => localStorage.setItem('dw.myinfo.v2', JSON.stringify({ people: [
    { id: 'me', relation: 'me', fields: { name: '김도어' } },
  ] })));
  await page.click('#btn-edit');
  await sleep(500);
  await page.click('[data-tool="sign"]');
  await page.waitForSelector('[data-tab="stamp"]');
  await page.click('[data-tab="stamp"]');
  await page.waitForSelector('.stamp-view img:not([hidden])', { timeout: 8000 });
  check('stamp name prefilled from my info', (await page.inputValue('.stamp-name')) === '김도어');
  check('stamp insert enabled', !(await page.isDisabled('[data-act="insert"]')));
  const px = await page.evaluate(async () => {
    const img = document.querySelector('.stamp-view img'); await img.decode();
    const c = document.createElement('canvas'); c.width = img.naturalWidth; c.height = img.naturalHeight;
    const g = c.getContext('2d'); g.drawImage(img, 0, 0);
    const d = g.getImageData(0, 0, c.width, c.height).data; let red = 0, other = 0, opaque = 0;
    for (let i = 0; i < d.length; i += 4) if (d[i + 3] > 128) { opaque++; if (d[i] > 150 && d[i + 1] < 90 && d[i + 2] < 90) red++; else other++; }
    return { red, other, opaque, corner: d[3] };
  });
  check('stamp is red ink on transparent', px.corner === 0 && px.red > 3000 && px.other < px.red * 0.2, JSON.stringify(px));
  await shot(page, 'stamp-1-round');
  await page.click('[data-shape="square"]'); await page.click('[data-font="brush"]');
  await sleep(500);
  await shot(page, 'stamp-2-square-brush');
  // 사진에서 가져오기: 누런 종이·그늘·붉은 원 도장 합성 사진 → 배경이 투명한 도장
  const fake = await page.evaluate(() => {
    const c = document.createElement('canvas'); c.width = 900; c.height = 700;
    const g = c.getContext('2d');
    const gr = g.createLinearGradient(0, 0, 900, 0); gr.addColorStop(0, '#eee7d6'); gr.addColorStop(1, '#b9b3a4');
    g.fillStyle = gr; g.fillRect(0, 0, 900, 700);
    g.strokeStyle = '#c2383a'; g.lineWidth = 16; g.beginPath(); g.arc(450, 350, 190, 0, 7); g.stroke();
    g.fillStyle = '#c2383a'; g.font = '700 150px "Noto Sans KR", sans-serif'; g.textAlign = 'center'; g.fillText('도장', 450, 400);
    return c.toDataURL('image/png').split(',')[1];
  });
  await page.setInputFiles('[data-act="photo-file"]', { name: 'stamp.png', mimeType: 'image/png', buffer: Buffer.from(fake, 'base64') });
  await page.waitForFunction(() => { const i = document.querySelector('.stamp-view img'); return i && !i.hidden && i.src.startsWith('data:'); }, null, { timeout: 8000 });
  await sleep(300);
  const ph = await page.evaluate(async () => {
    const img = document.querySelector('.stamp-view img'); await img.decode();
    const c = document.createElement('canvas'); c.width = img.naturalWidth; c.height = img.naturalHeight;
    const g = c.getContext('2d'); g.drawImage(img, 0, 0);
    const d = g.getImageData(0, 0, c.width, c.height).data; let opaque = 0, white = 0;
    for (let i = 0; i < d.length; i += 4) if (d[i + 3] > 128) { opaque++; if (d[i] > 235 && d[i + 1] > 235) white++; }
    return { w: c.width, h: c.height, corner: d[3], opaque, white, total: c.width * c.height };
  });
  check('photo stamp: background transparent, cropped to ink', ph.corner === 0 && ph.white === 0 && ph.opaque > 2000 && ph.w < 520 && ph.w > 330, JSON.stringify(ph));
  await shot(page, 'stamp-3-photo');
  await page.click('[data-act="insert"]');
  await sleep(300);
  await tapPage(page, 0.8, 0.9);
  await sleep(900);
  await page.click('#btn-done');
  await sleep(1500);
  const svg = openHwp(await savedBytes(page));
  let imgs = 0; for (let i = 0; i < svg.pageCount(); i++) imgs += (svg.renderPageSvg(i).match(/<image/g) ?? []).length;
  check('stamp picture placed in saved HWP', imgs >= 1, `${imgs} image`);
  // 다시 열면 저장한 줄에 도장이 있다
  await page.click('#btn-edit'); await sleep(400);
  await page.click('[data-tool="sign"]');
  await page.waitForSelector('.sign-thumb');
  check('stamp kept in saved strip', (await page.locator('.sign-thumb').count()) === 1);
  await ctx.close();
}

// ── HWP·PDF: "(인)·(서명)" 자리 찾기 ──
if (mine()) {
  const { ctx, page } = await openWith('sign-form.hwp');
  await page.click('#btn-edit');
  await sleep(500);
  await page.click('[data-tool="sign"]');
  await page.waitForSelector('[data-tab="stamp"]');
  await page.click('[data-tab="stamp"]');
  await page.fill('.stamp-name', '김도어');
  await page.waitForSelector('.stamp-view img:not([hidden])');
  await page.click('[data-act="insert"]');
  await page.waitForSelector('.sign-spot', { timeout: 8000 });
  const n = await page.locator('.sign-spot').count();
  check('HWP spots found for (인) and 서명:', n === 2, `${n}`);
  const box = await page.locator('.sign-spot').first().boundingBox();
  check('spot is at least 44px', box.width >= 44 && box.height >= 44, `${box.width}x${box.height}`);
  await shot(page, 'spot-1-hwp');
  await page.locator('.sign-spot').first().click();
  await sleep(1200);
  check('spots cleared after placing', (await page.locator('.sign-spot').count()) === 0);
  await page.click('#btn-done');
  await sleep(1500);
  const d = openHwp(await savedBytes(page));
  const svg = d.renderPageSvg(0);
  const im = /<image[^>]*>/.exec(svg)?.[0] ?? '';
  const num = (k) => Number(new RegExp(`${k}="([\\d.]+)"`).exec(im)?.[1] ?? NaN);
  const kim = [...svg.matchAll(/<text[^>]*x="([\d.]+)"[^>]*y="([\d.]+)"[^>]*>김<\/text>/g)].map((m) => ({ x: +m[1], y: +m[2] }))[0];
  const cy = num('y') + num('height') / 2, cx = num('x') + num('width') / 2;
  check('stamp centered on (인) line', !!kim && Math.abs(cy - (kim.y - 5)) < 16 && cx > kim.x + 20, `img c=(${cx.toFixed(0)},${cy.toFixed(0)}) 김=(${kim?.x},${kim?.y})`);
  await ctx.close();
}
if (mine()) {
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await page.click('#btn-edit');
  await sleep(600);
  await page.click('[data-tool="sign"]');
  await page.waitForSelector('[data-tab="stamp"]');
  await page.click('[data-tab="stamp"]');
  await page.fill('.stamp-name', '김도어');
  await page.waitForSelector('.stamp-view img:not([hidden])');
  await page.click('[data-act="insert"]');
  await page.waitForSelector('.sign-spot', { timeout: 8000 });
  check('PDF spot found for (서명)', (await page.locator('.sign-spot').count()) === 1);
  await shot(page, 'spot-2-pdf');
  await page.locator('.sign-spot').first().click();
  await sleep(500);
  check('PDF stamp placed on spot', (await page.locator('.pdf-sign').count()) === 1 && (await page.locator('.sign-spot').count()) === 0);
  await ctx.close();
}

// ── PDF: 표시 도구(그림 ✓) ──
if (mine()) {
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await shot(page, 'pdf-0-open');
  await page.click('#btn-edit', { timeout: 8000 });
  await sleep(800);
  await page.click('[data-tool="mark"]');
  await sleep(200);
  // 첫 네모(쪽 비율 대략 x 0.35, y 0.265)
  await tapPage(page, 0.34, 0.262);
  await sleep(500);
  check('PDF mark placed', (await page.locator('.pdf-sign').count()) === 1);
  await shot(page, 'pdf-1-mark');
  // 글자 도구로 빈 자리
  await page.click('[data-tool="text"]');
  await tapPage(page, 0.22, 0.395);
  await sleep(400);
  const hasInput = (await page.locator('.cell-input').count()) > 0;
  check('PDF text tool opens input on empty spot', hasInput);
  if (hasInput) { await page.keyboard.type('김새솔'); await page.keyboard.press('Enter'); await sleep(300); }
  await shot(page, 'pdf-2-text');
  await page.click('#btn-done');
  await sleep(2500);
  const bytes = await savedBytes(page);
  check('PDF saved and grew', bytes.length > readFileSync(path.join(here, 'consent-nofield.pdf')).length, `${bytes.length} bytes`);
  writeFileSync(path.join(outDir, 'pdf-saved.pdf'), bytes); // 눈 확인용(pdftoppm 등으로 그려 본다)
  await shot(page, 'pdf-3-saved');
  // 더보기 → 문제 알리기. 보낼 내용에 증상·형식은 있고 파일 이름은 없다.
  await page.click('#btn-more');
  await page.click('[data-act="report"]');
  await page.waitForSelector('[data-sym]');
  check('report send disabled before symptom', await page.isDisabled('[data-act="send"]'));
  await page.click('[data-sym="안 열려요"]');
  const body = await page.textContent('[data-act="preview"]');
  check('report preview has symptom and kind, no file name', body.includes('증상: 안 열려요') && body.includes('문서 형식: PDF') && !body.includes('consent'), body.replace(/\n/g, ' | '));
  await shot(page, 'pdf-4-report');
  await ctx.close();
}

// ── HWP: 보내기 전 점검 ──
if (mine()) {
  const src = readFileSync(path.join(here, 'pii-form.hwp'));
  const { ctx, page } = await openWith('pii-form.hwp');
  await page.click('#btn-share');
  await page.click('[data-send="orig"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 15000 });
  const sheet = await page.textContent('#sheet');
  check('PII sheet names kinds and counts, no number', sheet.includes('주민등록번호 1곳') && sheet.includes('계좌번호 1곳') && !sheet.includes('900101'), sheet.replace(/\s+/g, ' ').slice(0, 80));
  await shot(page, 'pii-1-sheet');
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => window.__sharedB64, null, { timeout: 15000 });
  const sent = openHwp(Buffer.from(await page.evaluate(() => window.__sharedB64), 'base64'));
  const t = docText(sent);
  check('masked copy has no original numbers', !t.includes('900101-1234568') && !t.includes('123456-01-123456'));
  check('masked copy has masked shape', t.includes('900101-1******') && t.includes('******'), '');
  check('phone number kept', t.includes('010-1234-5678'));
  check('working copy untouched', (await page.evaluate(() => window.__savedB64())) === src.toString('base64'));
  await ctx.close();
}

// ── HWP: 점검 시트의 미리 보기는 보내지 않고 찾은 자리를 강조한다 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.hwp');
  await page.click('#btn-share');
  await page.click('[data-send="orig"]');
  await page.waitForSelector('[data-act="preview"]', { timeout: 15000 });
  await page.click('[data-act="preview"]');
  await page.waitForSelector('.find-hit', { timeout: 8000 }).catch(() => {});
  check('PII preview opens find bar with a hit', (await page.locator('.findbar').isVisible()) && (await page.locator('.find-hit').count()) >= 1);
  check('PII preview does not send', (await page.evaluate(() => window.__sharedB64 ?? null)) === null && (await page.evaluate(() => window.__sharedCopy ?? 0)) === 0);
  await shot(page, 'pii-2-preview');
  await ctx.close();
}

// ── PDF로 보내기에도 점검: HWP는 가린 사본을 조판, DOCX는 인쇄 쪽 글자를 가린다 ──
if (mine()) for (const file of ['pii-form.hwp', 'pii-form.docx']) {
  const { ctx, page } = await openWith(file);
  await page.click('#btn-share');
  await page.click('[data-send="pdf"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 15000 });
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => window.__printText !== undefined, null, { timeout: 15000 });
  await sleep(500);
  // HWP 인쇄 쪽은 SVG 글자가 한 자씩 놓여 사이에 공백이 끼므로 공백을 걷고 본다.
  const t = (await page.evaluate(() => document.getElementById('print-root')?.textContent || window.__printText)).replace(/\s+/g, '');
  check(`${file} as PDF: printed pages masked`, !t.includes('1234568') && !t.includes('123456-01') && t.includes('1******') && t.includes('010-1234-5678'), `len=${t.length}`);
  await ctx.close();
}

// ── HWP: 번호 없는 문서는 점검 시트 없이 바로 보낸다 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp');
  await page.click('#btn-share');
  await page.click('[data-send="orig"]');
  await sleep(1500);
  check('no sheet when nothing found', (await page.locator('[data-act="mask"]').count()) === 0);
  check('plain copy shared', (await page.evaluate(() => window.__sharedCopy ?? 0)) === 1);
  await ctx.close();
}

// ── PDF: 보내기 전 점검 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.pdf');
  await page.click('#btn-share');
  await page.click('[data-send="orig"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 20000 });
  const sheet = await page.textContent('#sheet');
  check('PDF PII sheet counts and warns about flattened pages', sheet.includes('주민등록번호 1곳') && sheet.includes('글자를 고르거나') && !sheet.includes('900101'), '');
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => window.__sharedB64, null, { timeout: 30000 });
  const out = Buffer.from(await page.evaluate(() => window.__sharedB64), 'base64');
  writeFileSync(path.join(outDir, 'pii-masked.pdf'), out);
  const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
  const d = await pdfjs.getDocument({ data: new Uint8Array(out), useSystemFonts: true }).promise;
  const tc = (await (await d.getPage(1)).getTextContent()).items.map((i) => i.str).join('');
  check('masked PDF page has no text layer', tc.trim() === '', `len=${tc.length}`);
  check('masked PDF is a valid 1-page file', d.numPages === 1);
  await ctx.close();
}

// ── DOCX: 보내기 전 점검 ──
if (mine()) {
  const src = readFileSync(path.join(here, 'pii-form.docx'));
  const { ctx, page } = await openWith('pii-form.docx');
  await page.click('#btn-share');
  await page.click('[data-send="orig"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 15000 });
  const sheet = await page.textContent('#sheet');
  check('DOCX PII sheet names kinds, no number', sheet.includes('주민등록번호 1곳') && sheet.includes('계좌번호 1곳') && !sheet.includes('900101'));
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => window.__sharedB64, null, { timeout: 15000 });
  const { unzipSync, strFromU8 } = req(path.join(app, 'node_modules/fflate'));
  const xml = strFromU8(unzipSync(new Uint8Array(Buffer.from(await page.evaluate(() => window.__sharedB64), 'base64')))['word/document.xml']);
  check('DOCX masked copy has no original numbers, keeps phone', !xml.includes('1234568') && !xml.includes('123456-01') && xml.includes('1******') && xml.includes('010-1234-5678'));
  check('DOCX working copy untouched', (await page.evaluate(() => window.__savedB64())) === src.toString('base64'));
  await ctx.close();
}

// ── PDF: 직접 가리기 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await page.click('#btn-edit', { timeout: 8000 });
  await sleep(800);
  await page.click('[data-tool="redact"]');
  await sleep(200);
  const r = await page.locator('.page').first().boundingBox();
  await page.mouse.move(r.x + r.width * 0.08, r.y + r.height * 0.05);
  await page.mouse.down();
  await page.mouse.move(r.x + r.width * 0.5, r.y + r.height * 0.12, { steps: 6 });
  await page.mouse.move(r.x + r.width * 0.92, r.y + r.height * 0.2, { steps: 6 });
  await page.mouse.up();
  await sleep(300);
  check('PDF redact drag draws a box', (await page.locator('.pdf-redact').count()) === 1);
  await tapPage(page, 0.5, 0.6);
  await sleep(300);
  check('PDF redact tap adds a line-size box', (await page.locator('.pdf-redact').count()) === 2);
  check('redact tap does not open text input', (await page.locator('.cell-input').count()) === 0);
  await page.click('#btn-undo');
  await sleep(200);
  check('undo removes the last redact box', (await page.locator('.pdf-redact').count()) === 1);
  await shot(page, 'redact-1-box');
  await page.click('#btn-done');
  await page.waitForFunction(() => document.querySelectorAll('.pdf-redact').length === 0, null, { timeout: 20000 });
  await sleep(2500);
  const bytes = await savedBytes(page);
  writeFileSync(path.join(outDir, 'redact-saved.pdf'), bytes);
  const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
  const srcDoc = await pdfjs.getDocument({ data: new Uint8Array(readFileSync(path.join(here, 'consent-nofield.pdf'))), useSystemFonts: true }).promise;
  const d = await pdfjs.getDocument({ data: new Uint8Array(bytes), useSystemFonts: true }).promise;
  const tc = (await (await d.getPage(1)).getTextContent()).items.map((i) => i.str).join('');
  check('redacted PDF page 1 has no text layer', tc.trim() === '', `len=${tc.length}`);
  check('redacted PDF keeps page count', d.numPages === srcDoc.numPages, `${d.numPages}/${srcDoc.numPages}`);
  await ctx.close();
}

// ── 사진 도구: 합성 이력서의 사진 칸 / 띄워 놓기 / PDF ──
// 합성 사진(코드로 생성): 가로 3200×2400 JPEG. 부드러운 그러데이션 + 얼굴 비슷한 도형 + 가는 잡음 줄무늬.
const fakePhoto = (page) => page.evaluate(() => {
  const c = document.createElement('canvas'); c.width = 3200; c.height = 2400;
  const g = c.getContext('2d');
  const gr = g.createLinearGradient(0, 0, 3200, 2400); gr.addColorStop(0, '#9fb8d0'); gr.addColorStop(1, '#e9dcc7');
  g.fillStyle = gr; g.fillRect(0, 0, 3200, 2400);
  g.fillStyle = '#e8b99a'; g.beginPath(); g.ellipse(1600, 1000, 520, 680, 0, 0, 7); g.fill();
  g.fillStyle = '#2f4a7d'; g.fillRect(900, 1700, 1400, 700);
  let s = 7; const rnd = () => (s = (s * 16807) % 2147483647) / 2147483647;
  for (let i = 0; i < 6000; i++) { g.fillStyle = `rgba(${Math.floor(rnd() * 255)},${Math.floor(rnd() * 255)},${Math.floor(rnd() * 255)},0.35)`; g.fillRect(rnd() * 3200, rnd() * 2400, 24, 24); }
  return new Promise((res) => c.toBlob((b) => { const r = new FileReader(); r.onload = () => res(String(r.result).split(',')[1]); r.readAsDataURL(b); }, 'image/jpeg', 0.92));
});
// JPEG 머리(SOF)에서 크기.
const jpegSize = (bytes) => {
  for (let i = 2; i + 9 < bytes.length;) {
    if (bytes[i] !== 0xff) { i++; continue; }
    const m = bytes[i + 1];
    if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) return { h: (bytes[i + 5] << 8) | bytes[i + 6], w: (bytes[i + 7] << 8) | bytes[i + 8] };
    i += 2 + ((bytes[i + 2] << 8) | bytes[i + 3]);
  }
  return null;
};
if (mine()) {
  const srcLen = readFileSync(path.join(here, 'resume-form.hwp')).length;
  const { ctx, page } = await openWith('resume-form.hwp');
  await page.click('#btn-edit');
  await sleep(500);
  check('photo tool in toolbar', (await page.locator('[data-tool="photo"]').count()) === 1);
  await page.click('[data-tool="photo"]');
  await page.waitForSelector('[data-act="pick"]');
  check('photo sheet has pick and camera', (await page.locator('[data-act="camera"]').count()) === 1 && (await page.getAttribute('[data-act="camera-file"]', 'capture')) !== null);
  await shot(page, 'photo-1-sheet');
  const b64 = await fakePhoto(page);
  check('synthetic photo is a big JPEG', b64.length * 0.75 > 300000, `${Math.round(b64.length * 0.75 / 1024)}KB`);
  await page.setInputFiles('[data-act="pick-file"]', { name: 'me.jpg', mimeType: 'image/jpeg', buffer: Buffer.from(b64, 'base64') });
  await page.waitForSelector('.photo-frame canvas', { timeout: 15000 });
  const fb = await page.locator('.photo-frame').boundingBox();
  check('crop frame matches the 사진 cell ratio', Math.abs(fb.width / fb.height - 0.75) < 0.03, `${(fb.width / fb.height).toFixed(3)}`);
  check('crop sheet controls are 44px', (await page.locator('.photo-zoom input').boundingBox()).height >= 44 && (await page.locator('.sign-actions button').first().boundingBox()).height >= 44);
  // 확대 막대 + 끌기가 틀의 그림을 바꾼다
  const sig = () => page.evaluate(() => { const c = document.querySelector('.photo-frame canvas'); const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let h = 0; for (let i = 0; i < d.length; i += 97) h = (h * 31 + d[i]) | 0; return h; });
  const s0 = await sig();
  await page.evaluate(() => { const i = document.querySelector('.photo-zoom input'); i.value = '2'; i.dispatchEvent(new Event('input', { bubbles: true })); });
  const s1 = await sig();
  await page.mouse.move(fb.x + fb.width / 2, fb.y + fb.height / 2);
  await page.mouse.down(); await page.mouse.move(fb.x + fb.width / 2 + 30, fb.y + fb.height / 2 + 20, { steps: 4 }); await page.mouse.up();
  const s2 = await sig();
  check('zoom and drag change the framed picture', s0 !== s1 && s1 !== s2);
  await shot(page, 'photo-2-crop');
  await page.evaluate(() => { const i = document.querySelector('.photo-zoom input'); i.value = '1'; i.dispatchEvent(new Event('input', { bubbles: true })); });
  await page.click('.sign-actions [data-act="insert"]');
  await page.waitForSelector('.sign-spot', { timeout: 10000 });
  check('사진 cell pulses', (await page.locator('.sign-spot').count()) === 1);
  const sb = await page.locator('.sign-spot').first().boundingBox();
  check('photo spot is at least 44px', sb.width >= 44 && sb.height >= 44, `${sb.width}x${sb.height}`);
  await shot(page, 'photo-3-spot');
  await page.locator('.sign-spot').first().click();
  await sleep(1500);
  check('spot cleared after placing photo', (await page.locator('.sign-spot').count()) === 0);
  await shot(page, 'photo-4-placed');
  await page.click('#btn-done');
  await sleep(2000);
  const saved = await savedBytes(page);
  const grew = saved.length - srcLen;
  check('HWP photo adds ≤ 500KB', grew > 0 && grew <= 500 * 1024, `${Math.round(grew / 1024)}KB`);
  const d = openHwp(saved);
  const svg = d.renderPageSvg(0);
  const im = [...svg.matchAll(/<image[^>]*>/g)].map((m) => m[0]);
  check('photo stored as JPEG in HWP', im.length === 1 && im[0].includes('data:image/jpeg'), `${im.length} image`);
  const jb = Buffer.from(/base64,([^"]+)"/.exec(im[0] ?? '')?.[1] ?? '', 'base64');
  const js = jpegSize(jb) ?? { w: 0, h: 0 };
  check('stored photo ≤ 1200px, 3:4', Math.max(js.w, js.h) <= 1200 && Math.abs(js.w / js.h - 0.75) < 0.02, `${js.w}x${js.h} ${Math.round(jb.length / 1024)}KB`);
  const L = JSON.parse(d.getPageControlLayout(0));
  const imgC = L.controls.find((k) => k.type === 'image');
  const cell = L.controls.find((k) => k.type === 'table').cells.find((c) => c.rowSpan === 4);
  const inside = imgC && cell && imgC.x >= cell.x - 0.5 && imgC.y >= cell.y - 0.5 && imgC.x + imgC.w <= cell.x + cell.w + 0.5 && imgC.y + imgC.h <= cell.y + cell.h + 0.5;
  check('photo stays inside the 사진 cell', !!inside, imgC && cell ? `img ${imgC.x.toFixed(1)},${imgC.y.toFixed(1)} ${imgC.w.toFixed(1)}x${imgC.h.toFixed(1)} cell ${cell.x.toFixed(1)},${cell.y.toFixed(1)} ${cell.w.toFixed(1)}x${cell.h.toFixed(1)}` : 'missing');
  check('photo fills the cell (≥ 80% width)', !!inside && imgC.w >= cell.w * 0.8, imgC ? `${(imgC.w / cell.w).toFixed(2)}` : '');
  await ctx.close();
}
if (mine()) {
  // 칸이 아닌 자리를 누르면 띄워 놓는다(끌고 크기를 바꿀 수 있는 틀)
  const { ctx, page } = await openWith('resume-form.hwp');
  await page.click('#btn-edit');
  await sleep(500);
  await page.click('[data-tool="photo"]');
  await page.waitForSelector('[data-act="pick"]');
  await page.setInputFiles('[data-act="pick-file"]', { name: 'me.jpg', mimeType: 'image/jpeg', buffer: Buffer.from(await fakePhoto(page), 'base64') });
  await page.waitForSelector('.photo-frame canvas', { timeout: 15000 });
  await page.click('.sign-actions [data-act="insert"]');
  await page.waitForSelector('.sign-spot', { timeout: 10000 });
  await tapPage(page, 0.3, 0.6);
  await sleep(1500);
  check('photo outside a cell floats with a frame', (await page.locator('.sign-float').count()) === 1);
  await shot(page, 'photo-5-float');
  await ctx.close();
}
if (mine()) {
  const srcLen = readFileSync(path.join(here, 'consent-nofield.pdf')).length;
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await page.click('#btn-edit');
  await sleep(700);
  await page.click('[data-tool="photo"]');
  await page.waitForSelector('[data-act="pick"]');
  await page.setInputFiles('[data-act="pick-file"]', { name: 'me.jpg', mimeType: 'image/jpeg', buffer: Buffer.from(await fakePhoto(page), 'base64') });
  await page.waitForSelector('.photo-frame canvas', { timeout: 15000 });
  const fb = await page.locator('.photo-frame').boundingBox();
  check('PDF crop frame defaults to 3:4', Math.abs(fb.width / fb.height - 0.75) < 0.03, `${(fb.width / fb.height).toFixed(3)}`);
  await page.click('.sign-actions [data-act="insert"]');
  await sleep(500);
  check('PDF has no photo spot', (await page.locator('.sign-spot').count()) === 0);
  await tapPage(page, 0.7, 0.2);
  await sleep(600);
  check('PDF photo placed', (await page.locator('.pdf-sign').count()) === 1);
  const pb = await page.locator('.pdf-sign').first().boundingBox();
  check('PDF photo is 3:4', Math.abs(pb.width / pb.height - 0.75) < 0.03, `${(pb.width / pb.height).toFixed(3)}`);
  await shot(page, 'photo-6-pdf');
  await page.click('#btn-done');
  await sleep(3000);
  const bytes = await savedBytes(page);
  const grew = bytes.length - srcLen;
  check('PDF photo adds ≤ 500KB', grew > 0 && grew <= 500 * 1024, `${Math.round(grew / 1024)}KB`);
  check('PDF photo embedded as JPEG (DCT)', bytes.includes(Buffer.from('/DCTDecode')));
  await ctx.close();
}

// ── PDF: 글상자 지우기 ×는 고른 것만 보이고, 사진·서명은 글자를 피해 빈 곳에 놓인다 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await page.click('#btn-edit');
  await sleep(700);
  await page.click('[data-tool="text"]');
  const shownX = () => page.evaluate(() => [...document.querySelectorAll('.pdf-text')].map((e) => getComputedStyle(e.querySelector('.pdf-text-x')).display !== 'none'));
  for (const fx of [0.15, 0.45, 0.75]) { await tapPage(page, fx, 0.75); await sleep(300); await page.keyboard.type('가나다'); await page.keyboard.press('Enter'); await sleep(300); }
  check('PDF three text boxes placed', (await page.locator('.pdf-text').count()) === 3, String(await page.locator('.pdf-text').count()));
  check('PDF text × shows only on the last box', JSON.stringify(await shownX()) === '[false,false,true]', JSON.stringify(await shownX()));
  await tapPage(page, 0.5, 0.62); // 빈 자리: 입력 칸이 열리고 고르기는 풀린다
  await sleep(300);
  check('PDF page tap hides every text ×', (await shownX()).every((v) => v === false), JSON.stringify(await shownX()));
  await page.locator('.pdf-text').nth(1).click();
  await sleep(300);
  check('PDF tapping a box shows its × only', JSON.stringify(await shownX()) === '[false,true,false]', JSON.stringify(await shownX()));
  await page.keyboard.press('Enter');
  await sleep(300);
  // 사진: 날짜 줄("2026-12-18") 위를 누른다. 글이 있는 자리라면 옆이나 아래 빈 곳으로 옮겨져야 한다.
  await page.click('[data-tool="photo"]');
  await page.waitForSelector('[data-act="pick"]');
  await page.setInputFiles('[data-act="pick-file"]', { name: 'me.jpg', mimeType: 'image/jpeg', buffer: Buffer.from(await fakePhoto(page), 'base64') });
  await page.waitForSelector('.photo-frame canvas', { timeout: 15000 });
  await page.click('.sign-actions [data-act="insert"]');
  await sleep(500);
  // 쪽은 canvas로만 그려져 글자 줄이 DOM에 없다. 이 문서에서 날짜 값("2026-12-18") 한가운데의 쪽 비율 위치를 누른다.
  // 위치가 글자에서 벗어나면 옮기는 알림이 뜨지 않아 아래 검사가 실패한다.
  const pr = await page.locator('.page').first().boundingBox();
  const date = { x: pr.x + pr.width * 0.174, y: pr.y + pr.height * 0.353 };
  await page.mouse.click(date.x, date.y);
  await sleep(700);
  const moved = await page.evaluate(({ date, pr }) => {
    const pg = document.querySelector('.page').getBoundingClientRect();
    const s = document.querySelector('.pdf-sign');
    if (!s) return null;
    const r = s.getBoundingClientRect();
    const covers = r.left - 4 < date.x && r.right + 4 > date.x && r.top - 4 < date.y && r.bottom + 4 > date.y;
    const far = Math.hypot(date.x - (r.left + r.width / 2), date.y - (r.top + r.height / 2));
    return { covers, moved: r.top > date.y + 6 || r.left > date.x + 6 || r.right < date.x - 6, near: far < pr.height * 0.5, inside: r.left >= pg.left - 1 && r.right <= pg.right + 1 && r.top >= pg.top - 1 && r.bottom <= pg.bottom + 1, toast: document.querySelector('#toast')?.textContent ?? '' };
  }, { date, pr });
  check('PDF photo over the date line lands off the text', !!moved && !moved.covers && moved.moved && moved.near && moved.inside, JSON.stringify(moved));
  check('PDF free-spot toast names the move', !!moved && moved.toast.includes('글자를 가리지 않게 빈 곳에 놓았어요'), moved?.toast);
  await shot(page, 'pdf-free-spot');
  await ctx.close();
}

// ── HWP: 가리기 도구는 흐림 + 안내 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp');
  await page.click('#btn-edit', { timeout: 8000 });
  await sleep(500);
  check('HWP redact tool dimmed', await page.locator('[data-tool="redact"]').evaluate((b) => b.classList.contains('off')));
  await page.click('[data-tool="redact"]');
  await sleep(200);
  check('HWP redact tool explains auto masking', ((await page.textContent('#toast')) ?? '').includes('공유할 때'));
  check('HWP stays on text tool', (await page.locator('[data-tool="text"]').getAttribute('aria-pressed')) === 'true');
  await ctx.close();
}

// ── 사본 붙여 보내기: HWP 신청서 + 합성 신분증 1장 → PDF 한 파일, 마지막 쪽에 가린 사본 ──
if (mine()) {
  const pdflib = await import('pdf-lib');
  const nativePdf = readFileSync(path.join(here, 'consent-nofield.pdf'));
  const baseCount = (await pdflib.PDFDocument.load(nativePdf)).getPageCount();
  const hwpBytes = readFileSync(path.join(here, 'consent-checkbox.hwp'));
  const { ctx, page } = await openWith('consent-checkbox.hwp', { nativePdfB64: nativePdf.toString('base64') });
  // 합성 신분증(코드로 생성): 2400×1600. 왼쪽 파랑 칸(가리지 않음), 오른쪽 아래 초록 칸(가릴 곳, "뒷자리"). 작은 JPEG 잡음 없이 면 색만.
  const idB64 = await page.evaluate(() => {
    const c = document.createElement('canvas'); c.width = 2400; c.height = 1600;
    const g = c.getContext('2d');
    g.fillStyle = '#e4e8ee'; g.fillRect(0, 0, 2400, 1600);
    g.fillStyle = '#1f3fd0'; g.fillRect(120, 160, 900, 500);   // 보존: x 5~43%, y 10~41%
    g.fillStyle = '#10c010'; g.fillRect(1320, 880, 880, 420);  // 가릴 곳: x 55~92%, y 55~81%
    return new Promise((res) => c.toBlob((b) => { const r = new FileReader(); r.onload = () => res(String(r.result).split(',')[1]); r.readAsDataURL(b); }, 'image/jpeg', 0.95));
  });
  await page.click('#btn-share');
  await page.waitForSelector('[data-act="attach"]');
  check('share sheet has + 사본 붙이기', (await page.textContent('[data-act="attach"]')).includes('사본 붙이기'));
  await page.click('[data-act="attach"]');
  await page.waitForSelector('[data-act="pick"]');
  await page.setInputFiles('[data-act="pick-file"]', { name: 'id.jpg', mimeType: 'image/jpeg', buffer: Buffer.from(idB64, 'base64') });
  await page.waitForSelector('.att-stage canvas', { timeout: 15000 });
  check('redact step shows guidance', ((await page.textContent('#sheet')) ?? '').includes('주민번호 뒷자리·발급일을 가려 보세요'));
  check('primary says 그대로 붙이기 before any box', (await page.textContent('[data-act="ok"]')) === '그대로 붙이기');
  await sleep(700); // 시트가 올라오는 동안에는 자리가 움직인다
  const drag = async (x0, y0, x1, y1) => {
    const sb = await page.locator('.att-stage').boundingBox();
    await page.mouse.move(sb.x + sb.width * x0, sb.y + sb.height * y0);
    await page.mouse.down();
    await page.mouse.move(sb.x + sb.width * ((x0 + x1) / 2), sb.y + sb.height * ((y0 + y1) / 2));
    await page.mouse.move(sb.x + sb.width * x1, sb.y + sb.height * y1);
    await page.mouse.up();
  };
  await drag(0.5, 0.5, 0.97, 0.86); // 초록 칸(55~92%, 55~81%)을 넉넉히 덮는다
  check('drag draws a cover box', (await page.locator('.att-box').count()) === 1);
  check('primary says 가렸어요 after a box', (await page.textContent('[data-act="ok"]')) === '가렸어요');
  await shot(page, 'attach-1-redact');
  await page.click('[data-act="undo"]');
  check('undo removes the box', (await page.locator('.att-box').count()) === 0 && (await page.textContent('[data-act="ok"]')) === '그대로 붙이기');
  await drag(0.5, 0.5, 0.97, 0.86);
  await page.click('[data-act="ok"]');
  await page.waitForFunction(() => document.querySelector('.att-count')?.textContent?.includes('1장'), null, { timeout: 15000 });
  await shot(page, 'attach-2-added');
  await page.click('#sheet [data-act="close"]');
  await page.waitForSelector('[data-act="pdf"]');
  const rowText = (await page.textContent('[data-act="pdf"]')) ?? '';
  check('share sheet now sends PDF with copy note, no original/print row', rowText.includes('사본 1장') && (await page.locator('[data-act="orig"]').count()) === 0 && (await page.locator('[data-act="print"]').count()) === 0, rowText.slice(0, 60));
  await page.click('[data-send="pdf"]');
  await page.waitForFunction(() => (window.__sharedFiles ?? 0) >= 1, null, { timeout: 20000 });
  const sharedPath = await page.evaluate(() => window.__sharedPath);
  const outB64 = await page.evaluate((p) => window.__outB64(p), sharedPath);
  const merged = Buffer.from(outB64, 'base64');
  writeFileSync(path.join(outDir, 'attach-merged.pdf'), merged);
  check('shared file is one PDF named after the doc', sharedPath.endsWith('.pdf') && sharedPath.includes('consent-checkbox'), sharedPath);
  const md = await pdflib.PDFDocument.load(merged);
  check('merged PDF has document pages + 1 image page', md.getPageCount() === baseCount + 1, `${md.getPageCount()}/${baseCount}+1`);
  // 마지막 쪽 이미지(JPEG)를 꺼내 브라우저에서 풀어 픽셀을 본다.
  const last = md.getPages().at(-1);
  const xo = last.node.Resources().lookup(pdflib.PDFName.of('XObject'), pdflib.PDFDict);
  const imgStream = md.context.lookup(xo.entries()[0][1]);
  const jpg = Buffer.from(imgStream.contents);
  check('last page image is JPEG (DCT)', jpg[0] === 0xff && jpg[1] === 0xd8 && String(imgStream.dict.get(pdflib.PDFName.of('Filter'))) === '/DCTDecode', '');
  const sz = jpegSize(jpg);
  check('attached image shrunk to ≤1800px long side', sz && Math.max(sz.w, sz.h) === 1800 && Math.abs(sz.w / sz.h - 1.5) < 0.01, JSON.stringify(sz));
  const px = await page.evaluate(async (b64) => {
    const bmp = await createImageBitmap(await (await fetch('data:image/jpeg;base64,' + b64)).blob());
    const c = document.createElement('canvas'); c.width = bmp.width; c.height = bmp.height;
    const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
    const at = (fx, fy) => Array.from(g.getImageData(Math.round(bmp.width * fx), Math.round(bmp.height * fy), 1, 1).data.slice(0, 3));
    // 가린 곳(원래 초록 칸 안쪽)을 촘촘히 훑어 초록 기운이 하나라도 남았는지 센다.
    let greenish = 0, total = 0;
    const d = g.getImageData(Math.round(bmp.width * 0.56), Math.round(bmp.height * 0.56), Math.round(bmp.width * 0.35), Math.round(bmp.height * 0.24));
    for (let i = 0; i < d.data.length; i += 4) { total++; if (d.data[i + 1] > 100 && d.data[i + 1] - d.data[i] > 60) greenish++; }
    return { covered: at(0.73, 0.68), blue: at(0.2, 0.25), paper: at(0.5, 0.95), greenish, total };
  }, jpg.toString('base64'));
  check('covered region is burned black', px.covered.every((v) => v < 28), JSON.stringify(px.covered));
  check('no green source pixel survives under the cover', px.greenish === 0, `${px.greenish}/${px.total}`);
  check('uncovered image content is kept', px.blue[2] > 150 && px.blue[0] < 90 && px.paper[0] > 200, `${JSON.stringify(px.blue)} ${JSON.stringify(px.paper)}`);
  check('working copy untouched by attach', Buffer.compare(await savedBytes(page).catch(() => hwpBytes), hwpBytes) === 0, '');
  check('native PDF was held (not shared directly)', (await page.evaluate(() => window.__heldPrint)) === 1 && (await page.evaluate(() => window.__sharedFiles)) === 1, '');
  await ctx.close();
}

// ── 구형 Office: XLS는 XLSX 표 화면, DOC·PPT는 "글자만 보기" ──
if (mine()) {
  const { ctx, page } = await openWith('legacy-sheet.xls');
  const st = await page.textContent('#doc-status');
  check('XLS opens in the sheet viewer (2 sheets, read-only)', (await page.locator('.xlsx-table').count()) === 1 && st.includes('XLS') && st.includes('시트 2개') && st.includes('읽기 전용'), st);
  check('XLS cells readable', (await page.textContent('.xlsx-table')).includes('홍길동'));
  check('XLS has no edit button', await page.locator('#btn-edit').isHidden());
  await shot(page, 'xls-1-open');
  await page.click('#btn-share');
  await page.click('[data-send="pdf"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 15000 });
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => window.__printText !== undefined, null, { timeout: 15000 });
  await sleep(500);
  const t = (await page.evaluate(() => document.getElementById('print-root')?.textContent || window.__printText)).replace(/\s+/g, '');
  check('XLS as PDF: printed cells masked, other cells kept', !t.includes('1234568') && !t.includes('123456-01') && t.includes('1******') && t.includes('홍길동') && t.includes('92.5'), `len=${t.length}`);
  await ctx.close();
}
if (mine()) {
  const { ctx, page } = await openWith('legacy-form.doc');
  const st = await page.textContent('#doc-status');
  check('DOC opens as text-only view', (await page.locator('.legacy-page').count()) >= 1 && st.includes('DOC') && st.includes('글자만 보기') && st.includes('읽기 전용'), st);
  const txt = await page.textContent('#pages');
  check('DOC shows body, table cells and the text-only notice', txt.includes('이력서 양식') && txt.includes('홍길동') && txt.includes('010-1234-5678') && txt.includes('글자만 보여 드려요') && !txt.includes('HYPERLINK'));
  check('DOC has no edit button', await page.locator('#btn-edit').isHidden());
  await shot(page, 'doc-1-open');
  // 찾기: 글자 위치를 재서 하이라이트가 붙는다
  await page.click('#btn-more');
  await page.click('[data-act="find"]');
  await page.waitForSelector('.find-input', { timeout: 5000 });
  await page.fill('.find-input', '홍길동');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.find-hit', { timeout: 5000 }).catch(() => {});
  check('DOC find highlights a hit', (await page.locator('.find-hit').count()) >= 1);
  await ctx.close();
}
if (mine()) {
  // PDF 찾기: PDF.js 글자 조각에서 찾아 쪽 위에 하이라이트를 얹는다(공백 차이는 무시)
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await page.click('#btn-more');
  await page.click('[data-act="find"]');
  await page.waitForSelector('.find-input', { timeout: 5000 });
  await page.fill('.find-input', '동의');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.find-hit', { timeout: 8000 }).catch(() => {});
  const count = (await page.textContent('.find-count'))?.trim();
  const inPage = await page.evaluate(() => !!document.querySelector('#pages .page .find-hit.cur'));
  check('PDF find highlights hits on the page', (await page.locator('.find-hit').count()) >= 4 && inPage, count);
  await shot(page, 'pdf-find');
  await page.fill('.find-input', '수집 · 이용');
  await page.keyboard.press('Enter');
  await sleep(800);
  check('PDF find ignores spacing', (await page.textContent('.find-count'))?.trim() === '1/1', await page.textContent('.find-count'));
  await page.fill('.find-input', '없는글자');
  await page.keyboard.press('Enter');
  await sleep(800);
  check('PDF find says none for missing text', (await page.locator('.find-hit').count()) === 0 && (await page.textContent('.find-count')) === '없음');
  await ctx.close();
}
if (mine()) {
  // 원래 형식(DOC) 보내기: 번호는 가릴 수 없으니 가리기 단추 없이 안내하고, 그대로 보내거나 취소만
  const { ctx, page } = await openWith('legacy-form.doc');
  await page.click('#btn-share');
  check('DOC share sheet says PDF is text only', (await page.textContent('#sheet')).includes('글자만 담긴 PDF'));
  await page.click('[data-send="orig"]');
  await page.waitForSelector('[data-act="plain"]', { timeout: 15000 });
  const sheet = await page.textContent('#sheet');
  check('DOC original send: PII found, no mask button, tells to use PDF', sheet.includes('주민등록번호 1곳') && (await page.locator('[data-act="mask"]').count()) === 0 && sheet.includes('PDF로 보내면') && !sheet.includes('900101'));
  await page.click('[data-act="cancel"]');
  await sleep(500);
  check('DOC cancel sends nothing', (await page.evaluate(() => window.__sharedCopy ?? 0)) === 0);
  await ctx.close();
}
if (mine()) {
  const { ctx, page } = await openWith('legacy-form.doc');
  await page.click('#btn-share');
  await page.click('[data-send="pdf"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 15000 });
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => window.__printText !== undefined, null, { timeout: 15000 });
  await sleep(500);
  const t = (await page.evaluate(() => document.getElementById('print-root')?.textContent || window.__printText)).replace(/\s+/g, '');
  check('DOC as PDF: numbers masked, phone and text kept', !t.includes('1234568') && !t.includes('123456-01') && t.includes('1******') && t.includes('010-1234-5678') && t.includes('홍길동') && t.includes('글자만보여드려요'), `len=${t.length}`);
  await ctx.close();
}
if (mine()) {
  const { ctx, page } = await openWith('legacy-slides.ppt');
  const st = await page.textContent('#doc-status');
  check('PPT opens as text-only slides', (await page.locator('.legacy-page').count()) === 2 && st.includes('PPT') && st.includes('글자만 보기') && st.includes('2장') === false, st);
  const txt = await page.textContent('#pages');
  check('PPT shows slide text', txt.includes('학부모 안내') && txt.includes('글상자 안의 글자') && txt.includes('둘째 장 제목'));
  await ctx.close();
}
if (mine()) {
  // 이름과 내용이 어긋난 문서: .doc 이름의 DOCX(ZIP)는 DOCX로 연다
  const { ctx, page } = await openWith('pii-form.docx', { asName: 'resume.doc' });
  const st = await page.textContent('#doc-status');
  check('.doc named DOCX opens as DOCX', (await page.locator('.docx-page').count()) >= 1 && st.includes('DOCX'), st);
  await ctx.close();
}
if (mine()) {
  // 못 읽는 구형 문서(깨진 .doc): 열기 실패 대신 안내와 돌아갈 길
  const bad = path.join(outDir, 'bad.doc');
  writeFileSync(bad, Buffer.concat([Buffer.from([0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]), Buffer.alloc(600, 7)]));
  const { ctx, page } = await openWith('bad.doc', { from: bad });
  const msg = await page.textContent('.office-unsupported').catch(() => '');
  check('broken DOC shows guidance (PDF/DOCX), not a dead end', msg.includes('모양 그대로 못 열어요') && msg.includes('PDF나 DOCX로 저장해'), msg);
  check('back button still there', await page.locator('#btn-back').isVisible());
  await shot(page, 'doc-2-fail');
  await ctx.close();
}

// ── 제출 기한 띠: 찾으면 띠·목록·캘린더 넘기기·홈 D-n, 기한 말이 없으면 아무것도 안 뜬다 ──
if (mine()) {
  const { ctx, page } = await openWith('notice-deadline.hwp');
  await page.waitForSelector('.deadline-band', { timeout: 8000 }).catch(() => {});
  const band = page.locator('.deadline-band');
  const bt = ((await band.textContent().catch(() => '')) ?? '').replace(/\s+/g, ' ').trim();
  check('deadline band shown for "12월 5일(금)까지 제출"', await band.isVisible() && (await page.locator('.deadline-band .dl-main svg').count()) === 1 && bt.includes('12월 5일') && bt.includes('까지') && /D-(day|\d+)|D\+/.test(bt), bt);
  check('band ignores the date without a deadline word', !bt.includes('11월 30일'), bt);
  const sizes = await page.evaluate(() => [...document.querySelectorAll('.deadline-band button')].map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; }));
  check('band touch targets are 44px or more', sizes.length === 3 && sizes.every(([w, h]) => w >= 44 && h >= 44), JSON.stringify(sizes));
  check('band text is 16px', (await page.evaluate(() => getComputedStyle(document.querySelector('.dl-text')).fontSize)) === '16px');
  await shot(page, 'deadline-1-band');
  // 띠를 누르면 목록 시트(찾은 기한은 하나)
  await page.click('.dl-main');
  await page.waitForSelector('.dl-list', { timeout: 3000 });
  check('list sheet shows one deadline with its sentence', (await page.locator('.dl-row').count()) === 1 && (await page.textContent('.dl-list')).includes('제출'), (await page.textContent('.dl-list')).slice(0, 60));
  await shot(page, 'deadline-2-list');
  await page.click('#sheet [data-act="close"]');
  // [+] → Android 다리(ACTION_INSERT)를 흉내 내 받은 값을 본다
  await page.evaluate(() => { window.DoorWestCalendar = { insert: (...a) => { window.__cal = a; return true; } }; });
  await page.click('.deadline-band [data-act="add"]');
  const cal = await page.evaluate(() => window.__cal ?? null);
  check('[+] hands title/date/note to the calendar bridge', !!cal && cal[0] === 'notice-deadline' && cal[2] === 12 && cal[3] === 5 && cal[4] === '도어웨스트에서 찾은 제출 기한', JSON.stringify(cal));
  // 다리가 없는 환경: .ics 공유로 대신한다
  await page.evaluate(() => { delete window.DoorWestCalendar; });
  await page.click('.deadline-band [data-act="add"]');
  await page.waitForFunction(() => window.__sharedName !== undefined, null, { timeout: 5000 }).catch(() => {});
  const ics = await page.evaluate(() => (window.__sharedB64 ? decodeURIComponent(escape(atob(window.__sharedB64))) : ''));
  check('without a bridge, .ics is shared with the date and note', (await page.evaluate(() => window.__sharedName)) === 'notice-deadline.ics' && /DTSTART;VALUE=DATE:\d{4}1205/.test(ics) && ics.includes('SUMMARY:notice-deadline') && ics.includes('도어웨스트에서 찾은 제출 기한'), ics.replace(/\r?\n/g, ' | ').slice(0, 120));
  // 홈 목록에 D-n(폴더 정렬 뒤에도 그 문서의 행을 이름으로 찾는다)
  const rowSub = (name) => page.evaluate((n) => {
    const li = [...document.querySelectorAll('#recents li')].find((e) => e.querySelector('.name')?.textContent === n);
    return li?.querySelector('.sub')?.textContent ?? '';
  }, name);
  const openRowByName = (name) => page.evaluate((n) => {
    [...document.querySelectorAll('#recents li')].find((e) => e.querySelector('.name')?.textContent === n)?.querySelector('.swipe-front')?.click();
  }, name);
  await page.click('#btn-back');
  await sleep(500);
  const sub = await rowSub('notice-deadline.hwp');
  check('home row shows D-n', /D-(day|\d+)/.test(sub), sub);
  await shot(page, 'deadline-3-home');
  // 다시 열어 ×로 닫으면 이 문서에서는 다시 안 뜬다
  await openRowByName('notice-deadline.hwp');
  await page.waitForSelector('.deadline-band', { timeout: 8000 });
  await page.click('.deadline-band [data-act="hide"]');
  check('× hides the band', (await page.locator('.deadline-band').count()) === 0);
  await page.click('#btn-back');
  await sleep(400);
  await openRowByName('notice-deadline.hwp');
  await sleep(3000);
  check('closed band stays closed on reopen', (await page.locator('.deadline-band').count()) === 0);
  await page.click('#btn-back');
  await sleep(500);
  check('home D-n stays after closing the band', /D-(day|\d+)/.test(await rowSub('notice-deadline.hwp')));
  await ctx.close();
}
if (mine()) {
  const { ctx, page } = await openWith('notice-nodeadline.hwp');
  await sleep(3000);
  check('no band when the date has no deadline word', (await page.locator('.deadline-band').count()) === 0);
  await page.click('#btn-back');
  await sleep(500);
  check('no D-n on home when nothing found', !/D[-+]/.test(await page.evaluate(() => document.querySelector('#recents li .sub')?.textContent ?? '')));
  await ctx.close();
}
if (mine()) {
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await sleep(3000);
  check('no band for PDF without dates', (await page.locator('.deadline-band').count()) === 0);
  await ctx.close();
}
if (mine()) {
  const f = path.join(outDir, 'notice.docx');
  writeFileSync(f, (await import('./ooxml-fixtures.mjs')).noticeDocx());
  const { ctx, page } = await openWith('notice.docx', { from: f });
  await page.waitForSelector('.deadline-band', { timeout: 8000 }).catch(() => {});
  check('Office (DOCX): band shown', (await page.locator('.deadline-band').count()) === 1 && ((await page.textContent('.deadline-band')) ?? '').includes('12월 5일'));
  await ctx.close();
}

// ── 읽기 모드: header reader로 흐름형 읽기 화면, 글자 크기, 쪽 보기로 돌아가면 자리 유지, 문서는 그대로 ──
if (mine()) {
  const { ctx, page } = await openWith('field-trip-form.hwp');
  check('header reader button shown for HWP (44px+)', await page.locator('#btn-reader').isVisible() && (await page.locator('#btn-reader').boundingBox()).width >= 44);
  check('header reader button starts unpressed', (await page.getAttribute('#btn-reader', 'aria-pressed')) === 'false');
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 5000 });
  check('header reader button looks pressed in reading mode', (await page.getAttribute('#btn-reader', 'aria-pressed')) === 'true');
  await sleep(300);
  const rd = await page.evaluate(() => ({
    rows: [...document.querySelectorAll('#reader .rd-row')].map((r) => [r.querySelector('dt')?.textContent, r.querySelector('dd')?.textContent]),
    pagesHidden: getComputedStyle(document.getElementById('pages')).visibility === 'hidden',
    capsule: getComputedStyle(document.getElementById('capsule')).display,
    sw: [document.querySelector('.rd-scroll').scrollWidth, document.querySelector('.rd-scroll').clientWidth],
    status: document.getElementById('doc-status').textContent,
  }));
  check('reader shows table labels and values (student 5 + guardian 4)', rd.rows.length === 9 && rd.rows[0][0] === '성명' && rd.rows[0][1] === '비어 있음' && rd.rows.some((r) => r[0] === '연락처') && rd.rows.some((r) => r[0] === '관계'), JSON.stringify(rd.rows.slice(0, 3)));
  check('reader hides page view and capsule', rd.pagesHidden && rd.capsule === 'none');
  check('reader has no horizontal scroll at phone width', rd.sw[0] <= rd.sw[1] + 1, rd.sw.join('/'));
  const sizes = () => page.evaluate(() => {
    const px = (el) => parseFloat(getComputedStyle(el).fontSize);
    const body = document.querySelector('#reader .rd-p[data-ord="6"]');
    const all = [...document.querySelectorAll('#reader .rd-p, #reader .rd-row dt, #reader .rd-row dd')].map(px);
    return { body: px(body), min: Math.min(...all), step: document.querySelector('.rd-step').textContent };
  });
  const s0 = await sizes();
  check('reader text is 16px or more (default 18px)', s0.min >= 16 && s0.body === 18, JSON.stringify(s0));
  const btnBox = await page.evaluate(() => [...document.querySelectorAll('#reader .rd-bar button')].map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; }));
  check('reader bar buttons are 44px or more', btnBox.length === 2 && btnBox.every(([w, h]) => w >= 44 && h >= 44), JSON.stringify(btnBox));
  await shot(page, 'reader-1-form');
  await page.click('#reader [data-act="bigger"]');
  await page.click('#reader [data-act="bigger"]');
  await sleep(200);
  const s1 = await sizes();
  check('가+ makes the text bigger (computed style)', s1.body === 24 && s1.body > s0.body && s1.step === '4/6', JSON.stringify(s1));
  check('chosen size is remembered', (await page.evaluate(() => localStorage.getItem('dw.readSize'))) === '3');
  await shot(page, 'reader-2-big');
  for (let i = 0; i < 6; i++) await page.click('#reader [data-act="smaller"]', { force: true }).catch(() => {});
  const s2 = await sizes();
  check('가- stops at 16px (smallest step)', s2.body === 16 && await page.locator('#reader [data-act="smaller"]').isDisabled(), JSON.stringify(s2));
  check('reading does not dirty the document', (await page.textContent('#doc-status')).includes('읽기 전용') && !(await page.textContent('#doc-status')).includes('고친'));
  await page.click('#btn-reader');
  await sleep(300);
  check('"쪽 보기로" returns to the page view', await page.locator('#reader').isHidden() && (await page.locator('.page canvas').count()) >= 1 && await page.locator('#capsule').isVisible());
  // 고치기에서는 header reader가 없다(캡슐이 도구 막대로 바뀐다)
  await page.click('#btn-edit');
  await sleep(300);
  check('no header reader while editing', !(await page.locator('#btn-reader').isVisible()));
  await page.click('#btn-done');
  await sleep(500);
  const saved = await savedBytes(page).catch(() => null);
  check('edit-less read round trip leaves the document unchanged', (await page.textContent('#doc-status')).includes('읽기 전용'));
  await ctx.close();
}
// 여러 쪽 합성 문서(읽기 화면·읽어 주기 묶음이 같이 쓴다).
function writeLongDoc() {
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  const sayj = (r) => { const j = JSON.parse(r); if (j.ok === false) throw new Error(r); return j; };
  for (let p = 0; p < 220; p++) {
    const line = `${p + 1}번째 문단입니다. 읽기 모드 시험용 합성 글입니다.`;
    sayj(d.insertText(0, p, 0, line));
    sayj(d.splitParagraph(0, p, [...line].length));
  }
  const f = path.join(outDir, 'reader-long.hwp');
  writeFileSync(f, Buffer.from(d.exportHwp()));
  return { d, f };
}
if (mine()) {
  // 여러 쪽 문서: 보던 쪽에서 읽기 시작, 읽다가 돌아가면 읽던 자리의 쪽으로
  const { d, f } = writeLongDoc();
  const pages = d.pageCount();
  const pageOfOrd = (o) => JSON.parse(d.getPageOfPosition(0, o)).page;
  const { ctx, page } = await openWith('reader-long.hwp', { from: f });
  check('long fixture has several pages', pages >= 4, `${pages}`);
  // 쪽 보기에서 3쪽(인덱스 2)으로 스크롤
  await page.evaluate((i) => { const el = document.querySelectorAll('.page')[i]; document.getElementById('pages').scrollTop = el.offsetTop - 64; }, 2);
  await sleep(500);
  const t = await page.evaluate(() => { const t0 = performance.now(); document.getElementById('btn-reader').click(); return performance.now() - t0; });
  await page.waitForSelector('#reader:not([hidden]) .rd-p');
  check('reader first screen appears within 0.5s', t < 500, `${Math.round(t)}ms`);
  const first = await page.evaluate(() => {
    const r = document.querySelector('.rd-scroll').getBoundingClientRect();
    const el = document.elementFromPoint(r.left + r.width / 2, r.top + 20)?.closest('[data-ord]');
    return el ? Number(el.dataset.ord) : -1;
  });
  check('reader starts at the page being viewed', first >= 0 && pageOfOrd(first) === 2, `ord=${first} page=${pageOfOrd(first)}`);
  await page.waitForFunction(() => document.querySelector('.rd-status')?.textContent === '', null, { timeout: 15000 });
  check('whole document flows in after the first screen', (await page.locator('#reader .rd-p').count()) >= 200, `${await page.locator('#reader .rd-p').count()}`);
  const kept = await page.evaluate(() => {
    const sc = document.querySelector('.rd-scroll');
    const r = sc.getBoundingClientRect();
    const el = document.elementFromPoint(r.left + r.width / 2, r.top + 20)?.closest('[data-ord]');
    return el ? Number(el.dataset.ord) : -1;
  });
  check('filling in earlier text does not move the reading spot', kept === first, `${first} -> ${kept}`);
  // 읽기에서 한참 아래로
  await page.evaluate(() => { const sc = document.querySelector('.rd-scroll'); sc.scrollTop = sc.scrollTop + sc.clientHeight * 18; });
  await sleep(300);
  const topOrd = await page.evaluate(() => {
    const r = document.querySelector('.rd-scroll').getBoundingClientRect();
    const el = document.elementFromPoint(r.left + r.width / 2, r.top + 20)?.closest('[data-ord]');
    return el ? Number(el.dataset.ord) : -1;
  });
  const want = pageOfOrd(topOrd);
  check('scrolled further down in the reader', topOrd > first && want > 2, `ord=${topOrd} page=${want}`);
  // 집중 보기: 아래로 넘기면 막대가 비켜나고, 글을 한 번 누르면 돌아온다. 그 사이 읽던 문단은 제자리.
  // 화면의 같은 자리(창 가운데)에 있는 문단. 막대가 접히고 펴져도 눈에 보이는 글이 그대로인지 본다.
  const ordAt = (mid) => page.evaluate((mid) => {
    const y = mid ? innerHeight / 2 : document.querySelector('.rd-scroll').getBoundingClientRect().top + 20;
    const el = [...document.querySelectorAll('#reader [data-ord]')].find((e) => e.getBoundingClientRect().bottom > y);
    return el ? Number(el.dataset.ord) : -1;
  }, mid);
  const readMid = () => ordAt(true);
  // 손가락으로 넘긴 것처럼: 닿고 → 넘기고 → 뗀다(앱은 손가락·휠 뒤의 스크롤에만 반응한다).
  await page.evaluate(() => { const sc = document.querySelector('.rd-scroll'); sc.scrollTop -= 400; }); // 끝에 닿아 있으면 더 못 넘기므로 조금 올려 둔다
  await sleep(200);
  await page.evaluate(() => {
    const sc = document.querySelector('.rd-scroll');
    sc.dispatchEvent(new TouchEvent('touchstart', { bubbles: true }));
    sc.dispatchEvent(new TouchEvent('touchmove', { bubbles: true }));
    sc.scrollTop += 120;
    sc.dispatchEvent(new TouchEvent('touchend', { bubbles: true }));
  });
  await sleep(400);
  check('scrolling down hides the bars (calm view)', await page.evaluate(() => document.body.classList.contains('calm')));
  const calmOrd = await readMid();
  {
    const box = await page.locator('#reader .rd-scroll').boundingBox();
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  }
  await sleep(500);
  check('one tap on the text brings the bars back', await page.evaluate(() => !document.body.classList.contains('calm')));
  check('bars coming back keep the paragraph being read', Math.abs((await readMid()) - calmOrd) <= 1, `${calmOrd}`);
  const shownTop = await ordAt(false);
  // 글자 크기를 바꿔도 읽던 문단이 그대로
  await page.click('#reader [data-act="bigger"]');
  await sleep(200);
  const afterSize = await ordAt(false);
  check('changing the size keeps the paragraph being read', Math.abs(afterSize - shownTop) <= 1, `${shownTop} -> ${afterSize}`);
  await page.click('#btn-reader');
  await sleep(500);
  const back = await page.evaluate(() => {
    const pg = document.getElementById('pages');
    const top = pg.getBoundingClientRect().top + 70;
    return [...document.querySelectorAll('.page')].findIndex((e) => e.getBoundingClientRect().bottom > top);
  });
  check('returning to page view lands on the page being read', Math.abs(back - wantPageFor(afterSize)) <= 0, `back=${back} want=${wantPageFor(afterSize)}`);
  check('long document untouched (status read-only)', (await page.textContent('#doc-status')).includes('읽기 전용'));
  await ctx.close();
  function wantPageFor(o) { return pageOfOrd(o); }
}
// ── 읽기 모드: DOCX·PDF(베타) ──
const { PDFDocument, StandardFonts } = req(path.join(app, 'node_modules/@cantoo/pdf-lib'));
const topOrdOf = (page) => page.evaluate(() => {
  const r = document.querySelector('.rd-scroll').getBoundingClientRect();
  for (const dy of [4, 20, 44, 80, 130]) {
    const el = document.elementFromPoint(r.left + r.width / 2, r.top + dy)?.closest('[data-ord]');
    if (el && el.getBoundingClientRect().bottom - r.top >= 28) return Number(el.dataset.ord);
  }
  return -1;
});
const pageIndexNow = (page) => page.evaluate(() => {
  const top = document.getElementById('pages').getBoundingClientRect().top + 70;
  return [...document.querySelectorAll('#pages > .page')].findIndex((e) => e.getBoundingClientRect().bottom > top);
});
const scrollToPage = async (page, i) => { await page.evaluate((k) => { const el = document.querySelectorAll('#pages > .page')[k]; document.getElementById('pages').scrollTop = el.offsetTop - 64; }, i); await sleep(500); };
if (mine()) {
  // DOCX: 문단·글자가 읽기 화면에 나오고, 베타 안내는 없고, 쪽 보기로 돌아간다
  const { ctx, page } = await openWith('pii-form.docx');
  check('header reader shown for DOCX', await page.locator('#btn-reader').isVisible());
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 8000 });
  const t = await page.evaluate(() => document.querySelector('#reader .rd-col').textContent);
  check('DOCX reader shows body text', t.includes('개인정보 확인서') && t.includes('900101-1234568') && t.includes('010-1234-5678'), t.slice(0, 80));
  check('DOCX reader has no beta note', await page.locator('#reader .rd-note').isHidden());
  check('DOCX reader has no horizontal scroll', await page.evaluate(() => { const s = document.querySelector('.rd-scroll'); return s.scrollWidth <= s.clientWidth + 1; }));
  await shot(page, 'reader-docx');
  await page.click('#btn-reader');
  await sleep(300);
  check('DOCX "쪽 보기로" returns to the page view', await page.locator('#reader').isHidden() && (await page.locator('.docx-page').count()) >= 1);
  check('DOCX untouched after reading', (await page.textContent('#doc-status')).includes('읽기 전용'));
  // 고치는 중에는 header reader가 없다
  await page.click('#btn-edit').catch(() => {});
  await sleep(300);
  check('no header reader while editing DOCX', !(await page.locator('#btn-reader').isVisible()));
  await ctx.close();
}
if (mine()) {
  // 여러 쪽 DOCX: 보던 쪽에서 읽기 시작, 돌아가면 읽던 쪽으로(쪽 구획 근사)
  const f = path.join(outDir, 'paged.docx');
  writeFileSync(f, (await import('./ooxml-fixtures.mjs')).pagedDocx(8));
  const { ctx, page } = await openWith('paged.docx', { from: f });
  const n = await page.locator('.docx-page').count();
  check('paged DOCX renders several pages', n >= 7, `${n}`);
  await scrollToPage(page, 2);
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 8000 });
  await page.waitForFunction(() => document.querySelector('.rd-status')?.textContent === '', null, { timeout: 8000 });
  const t0 = await topOrdOf(page);
  const heading = await page.evaluate((o) => document.querySelector(`#reader [data-ord="${o}"]`)?.textContent ?? '', t0);
  check('DOCX reader starts at the page being viewed', heading.startsWith('3쪽'), heading);
  await page.evaluate(() => { const sc = document.querySelector('.rd-scroll'); sc.scrollTop = sc.scrollTop + sc.clientHeight * 0.9; });
  await sleep(300);
  await page.click('#btn-reader');
  await sleep(500);
  const back = await pageIndexNow(page);
  check('DOCX returning lands on the page being read (±1)', Math.abs(back - 2) <= 1, `back=${back} ord=${t0}`);
  await ctx.close();
}
if (mine()) {
  // PDF: 베타 안내 상시, 본문 글자, 줄·문단 묶기, 쪽 보기 복귀
  const { ctx, page } = await openWith('consent-nofield.pdf');
  await sleep(800);
  check('header reader shown for PDF', await page.locator('#btn-reader').isVisible());
  const ms = await page.evaluate(() => { const t0 = performance.now(); document.getElementById('btn-reader').click(); return performance.now() - t0; });
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 8000 });
  const noteTxt = await page.textContent('#reader .rd-note-txt');
  check('PDF reader shows the text-only note (no beta)', (await page.locator('#reader .rd-note').isVisible()) && noteTxt.trim().startsWith('PDF는 글만 모아 보여 드려요') && !noteTxt.includes('베타'), noteTxt);
  const xBox = await page.locator('#reader .rd-note-x').boundingBox();
  check('note close button is 44px', !!xBox && xBox.width >= 44 && xBox.height >= 44, JSON.stringify(xBox));
  const ps = await page.evaluate(() => [...document.querySelectorAll('#reader .rd-p')].map((p) => p.textContent));
  check('PDF reader has the body text as paragraphs', ps.some((x) => x.includes('개인정보 수집·이용 동의서')) && ps.some((x) => x.includes('1. 수집 항목: 성명, 연락처')) && ps.some((x) => x.includes('2. 이용 목적: 체험학습 안내')), JSON.stringify(ps));
  check('PDF reader text is 16px or more', await page.evaluate(() => [...document.querySelectorAll('#reader .rd-p')].every((e) => parseFloat(getComputedStyle(e).fontSize) >= 16)));
  check('note text is the smaller 14px', await page.evaluate(() => parseFloat(getComputedStyle(document.querySelector('#reader .rd-note-txt')).fontSize) >= 14));
  await page.click('#reader .rd-note-x');
  check('closing the note hides it', await page.locator('#reader .rd-note').isHidden());
  check('PDF reader has no horizontal scroll', await page.evaluate(() => { const s = document.querySelector('.rd-scroll'); return s.scrollWidth <= s.clientWidth + 1; }));
  check('PDF reader first screen is quick (click handler returns <0.5s)', ms < 500, `${Math.round(ms)}ms`);
  await shot(page, 'reader-pdf');
  await page.click('#btn-reader');
  await sleep(300);
  check('PDF "쪽 보기로" returns to the canvas page view', await page.locator('#reader').isHidden() && (await page.locator('.page canvas').count()) >= 1);
  check('beta note hidden again after closing', await page.locator('#reader .rd-note').isHidden());
  await ctx.close();
}
if (mine()) {
  // 여러 쪽 PDF(시험 중 생성): 쪽 번호가 정확히 유지된다
  const pdf = await PDFDocument.create();
  const font = await pdf.embedFont(StandardFonts.Helvetica);
  for (let i = 1; i <= 8; i++) {
    const pg = pdf.addPage([595, 842]);
    pg.drawText(`Section ${i} title`, { x: 60, y: 760, size: 20, font });
    for (let k = 0; k < 6; k++) pg.drawText(`Page ${i} line ${k + 1} of the synthetic reading mode test document text`, { x: 60, y: 700 - k * 16, size: 12, font });
  }
  const f = path.join(outDir, 'paged.pdf');
  writeFileSync(f, Buffer.from(await pdf.save()));
  const { ctx, page } = await openWith('paged.pdf', { from: f });
  await scrollToPage(page, 4);
  const cur = await pageIndexNow(page);
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 8000 });
  const first = await topOrdOf(page);
  check('PDF reader starts at the page being viewed (exact)', first === cur && cur === 4, `ord=${first} page=${cur}`);
  await page.waitForFunction(() => document.querySelector('.rd-status')?.textContent === '', null, { timeout: 15000 });
  check('PDF whole document flows in', (await page.locator('#reader .rd-p').count()) >= 8, `${await page.locator('#reader .rd-p').count()}`);
  check('filling in earlier pages keeps the reading spot', (await topOrdOf(page)) === first);
  await page.evaluate(() => { const sc = document.querySelector('.rd-scroll'); const el = [...document.querySelectorAll('#reader [data-ord="6"]')][0]; sc.scrollTop += el.getBoundingClientRect().top - sc.getBoundingClientRect().top - 4; });
  await sleep(300);
  const at = await topOrdOf(page);
  await page.click('#btn-reader');
  await sleep(500);
  const back = await pageIndexNow(page);
  check('PDF returning lands on exactly the page being read', at === 6 && back === 6, `read=${at} back=${back}`);
  await ctx.close();
}
if (mine()) {
  // 글자 없는 PDF(그림만): 막다른 길 없이 토스트로 알리고 읽기 화면은 열지 않는다
  const pdf = await PDFDocument.create();
  const png = await pdf.embedPng(Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64'));
  for (let i = 0; i < 2; i++) { const pg = pdf.addPage([595, 842]); pg.drawImage(png, { x: 50, y: 300, width: 500, height: 400 }); }
  const f = path.join(outDir, 'image-only.pdf');
  writeFileSync(f, Buffer.from(await pdf.save()));
  const { ctx, page } = await openWith('image-only.pdf', { from: f });
  await sleep(500);
  check('header reader shown for image-only PDF (explains on tap)', await page.locator('#btn-reader').isVisible());
  await page.click('#btn-reader');
  await sleep(1200);
  check('image-only PDF: toast explains and reader stays closed', ((await page.textContent('#toast')) ?? '').includes('이 PDF는 그림이라 글자를 읽을 수 없어요') && await page.locator('#reader').isHidden());
  check('image-only PDF: page view still usable', (await page.locator('.page canvas').count()) >= 1 && await page.locator('#capsule').isVisible());
  await ctx.close();
}
if (mine()) {
  // ── 읽어 주기: 가짜 OS 다리(window.DoorWestSpeech)로 읽는 순서·강조·멈춤을 본다 ──
  const fake = () => {
    window.__sp = { speaks: [], stops: 0 };
    window.DoorWestSpeech = { speak: (t, r, id) => { window.__sp.speaks.push({ t, r, id }); return true; }, stop: () => { window.__sp.stops++; } };
  };
  const last = (page) => page.evaluate(() => window.__sp.speaks.at(-1));
  const say = (page) => page.evaluate(() => [...document.querySelectorAll('#reader .rd-say')].map((e) => e.textContent.replace(/\s+/g, ' ').trim()));
  const endLast = (page) => page.evaluate(() => { const l = window.__sp.speaks.at(-1); window.__dwSpeech('end', l.id); });
  const speaks = (page) => page.evaluate(() => window.__sp.speaks.length);
  const playLabel = (page) => page.textContent('#reader .rd-play').then((t) => t.trim());

  const { ctx, page } = await openWith('field-trip-form.hwp');
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 5000 });
  check('no read-aloud row without an OS speech bridge', (await page.locator('#reader .rd-voice').count()) === 0);
  await page.click('#btn-reader');
  await sleep(300);
  await page.evaluate(fake);
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 5000 });
  await sleep(500);
  const vb = await page.evaluate(() => [...document.querySelectorAll('#reader .rd-voice button')].map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height), parseFloat(getComputedStyle(b).fontSize)]; }));
  check('read-aloud row: play + 3 speed buttons, all 44px+ and 16px+', vb.length === 4 && vb.every(([w, h, f]) => w >= 44 && h >= 44 && f >= 16), JSON.stringify(vb));
  check('speed buttons are 0.8x 1.0x 1.2x with 1.0x chosen', JSON.stringify(await page.$$eval('#reader .rd-rate', (b) => b.map((x) => [x.textContent, x.getAttribute('aria-checked')]))) === JSON.stringify([['0.8x', 'false'], ['1.0x', 'true'], ['1.2x', 'false']]));
  check('read-aloud row fits phone width', await page.evaluate(() => { const s = document.querySelector('#reader .rd-voice'); return s.scrollWidth <= s.clientWidth + 1; }));
  await shot(page, 'reader-voice-1-idle');

  // 읽어 주기: 맨 위 문단부터 읽고 그 문단이 칠해진다
  const firstTop = await page.evaluate(() => { const sc = document.querySelector('.rd-scroll').getBoundingClientRect(); return [...document.querySelectorAll('#reader [data-u]')].find((e) => e.getBoundingClientRect().bottom - sc.top >= 28)?.textContent.replace(/\s+/g, ' ').trim(); });
  await page.click('#reader .rd-play');
  await sleep(200);
  const s1 = await last(page);
  const sq = (x) => x.replace(/[\s,.]/g, '').replace(/비어있음/g, '');
  check('play speaks the first visible paragraph', (await speaks(page)) === 1 && sq(s1.t) === sq(firstTop), `${s1.t} | ${firstTop}`);
  check('speaks at normal rate with an increasing request id', s1.r === 1 && s1.id > 0, JSON.stringify(s1));
  check('button turns into pause (멈춤)', (await playLabel(page)) === '멈춤');
  check('exactly one paragraph is highlighted', (await say(page)).length === 1);
  await shot(page, 'reader-voice-2-playing');
  // 끝 콜백 → 다음 문단으로 강조·읽기가 이어진다
  const h1 = await say(page);
  await endLast(page);
  await sleep(200);
  const h2 = await say(page);
  check('end callback moves highlight and speaks the next unit', (await speaks(page)) === 2 && h2.length === 1 && h2[0] !== h1[0], `${h1[0]} -> ${h2[0]}`);
  check('highlighted unit is on screen', await page.evaluate(() => { const e = document.querySelector('#reader .rd-say').getBoundingClientRect(); const s = document.querySelector('.rd-scroll').getBoundingClientRect(); return e.bottom > s.top && e.top < s.bottom; }));
  // 늦은(지난 번호) 소식은 무시한다
  await page.evaluate(() => window.__dwSpeech('end', 1));
  await sleep(100);
  check('stale end callback is ignored', (await speaks(page)) === 2);
  // 속도: 기억되고 읽는 중이면 바로 새 속도로 다시 읽는다
  await page.click('#reader .rd-rate[data-rate="1.2"]');
  await sleep(150);
  check('changing speed re-speaks at the new rate and remembers it', (await last(page)).r === 1.2 && (await speaks(page)) === 3 && (await page.evaluate(() => localStorage.getItem('dw.readRate'))) === '1.2' && (await page.getAttribute('#reader .rd-rate[data-rate="1.2"]', 'aria-checked')) === 'true');
  // 멈춤
  const stops0 = await page.evaluate(() => window.__sp.stops);
  await page.click('#reader .rd-play');
  await sleep(100);
  check('pause calls stop and clears highlight', (await page.evaluate(() => window.__sp.stops)) > stops0 && (await say(page)).length === 0 && (await playLabel(page)) === '읽어 주기');
  // 크기 변경 → 멈춤
  await page.click('#reader .rd-play');
  await sleep(150);
  const stops1 = await page.evaluate(() => window.__sp.stops);
  await page.click('#reader [data-act="bigger"]');
  await sleep(100);
  check('changing text size stops reading', (await page.evaluate(() => window.__sp.stops)) > stops1 && (await say(page)).length === 0 && (await playLabel(page)) === '읽어 주기');
  // 앱이 뒤로 가면 멈춤
  await page.click('#reader .rd-play');
  await sleep(150);
  const stops2 = await page.evaluate(() => window.__sp.stops);
  await page.evaluate(() => { Object.defineProperty(document, 'hidden', { value: true, configurable: true }); document.dispatchEvent(new Event('visibilitychange')); });
  await sleep(100);
  check('going to background stops reading', (await page.evaluate(() => window.__sp.stops)) > stops2 && (await playLabel(page)) === '읽어 주기');
  await page.evaluate(() => { delete document.hidden; });
  // 한국어 음성 없음 → 안내
  await page.click('#reader .rd-play');
  await sleep(150);
  await page.evaluate(() => window.__dwSpeech('nodata', window.__sp.speaks.at(-1).id));
  await sleep(200);
  check('missing voice shows guidance and stops', ((await page.textContent('#toast')) ?? '').includes('이 기기에서 읽어 줄 음성을 찾지 못했어요') && (await playLabel(page)) === '읽어 주기');
  // 끝까지 읽으면 저절로 멈춘다
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.evaluate(() => { document.querySelector('.rd-scroll').scrollTop = 1e6; });
  await sleep(300);
  await page.click('#reader .rd-play');
  await sleep(150);
  const n0 = await speaks(page);
  for (let i = 0; i < 400 && (await playLabel(page)) === '멈춤'; i++) { await endLast(page); await sleep(30); }
  check('reading to the end stops by itself', (await playLabel(page)) === '읽어 주기' && (await say(page)).length === 0, `speaks +${(await speaks(page)) - n0}`);
  // 대비: 읽는 문단 배경 위의 글자색이 밝은·어두운 모드 모두 4.5:1 이상
  await page.click('#reader .rd-play');
  await sleep(150);
  const contrast = () => page.evaluate(() => {
    const cv = document.createElement('canvas'); cv.width = cv.height = 1; const c = cv.getContext('2d', { willReadFrequently: true });
    const rgb = (v) => { c.clearRect(0, 0, 1, 1); c.fillStyle = '#000'; c.fillStyle = v; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3); };
    const lum = ([r, g, b]) => { const f = (x) => { x /= 255; return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    const el = document.querySelector('#reader .rd-say'); const cs = getComputedStyle(el);
    const worst = [el, ...el.querySelectorAll('dt, dd, th, td')].map((e) => { const a = lum(rgb(getComputedStyle(e).color)); const b = lum(rgb(cs.backgroundColor)); return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05); });
    return Math.min(...worst);
  });
  const cl = await contrast();
  await page.evaluate(() => { document.documentElement.dataset.mode = 'dark'; });
  const cd = await contrast();
  await page.evaluate(() => { delete document.documentElement.dataset.mode; });
  check('highlight keeps text contrast at 4.5:1 or more (light and dark)', cl >= 4.5 && cd >= 4.5, `light=${cl.toFixed(1)} dark=${cd.toFixed(1)}`);
  // 쪽 보기로 → 멈춤
  const stops3 = await page.evaluate(() => window.__sp.stops);
  await page.click('#btn-reader');
  await sleep(300);
  check('"쪽 보기로" stops reading', (await page.evaluate(() => window.__sp.stops)) > stops3 && (await page.locator('#reader .rd-say').count()) === 0);
  // 다리가 사라진 환경: 도구 줄이 숨는다
  await page.evaluate(() => { delete window.DoorWestSpeech; });
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p', { timeout: 5000 });
  check('row hides when the speech bridge disappears', await page.locator('#reader .rd-voice').isHidden());
  await ctx.close();
}
if (mine()) {
  // 긴 문서: 읽는 동안 뒤쪽 덩어리가 도착해도 끊기지 않고 문서 순서대로 이어 읽는다
  const { f } = writeLongDoc();
  const { ctx, page } = await openWith('reader-long.hwp', { from: f });
  await page.evaluate(() => { window.__sp = { speaks: [], stops: 0 }; window.DoorWestSpeech = { speak: (t, r, id) => { window.__sp.speaks.push({ t, r, id }); return true; }, stop: () => { window.__sp.stops++; } }; });
  // 뒤쪽 덩어리는 reader.ts의 idle()(requestIdleCallback)로만 이어 붙는다. 재생을 누를 때까지 그 호출을 붙잡아
  // 두어, 부하에 따라 덩어리가 먼저 다 도착해 버리는 경주를 없앤다(결정적 신호).
  await page.evaluate(() => { window.__idleQ = []; window.__idleOrig = window.requestIdleCallback; window.requestIdleCallback = (f) => { window.__idleQ.push(f); return 0; }; });
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden]) .rd-p');
  await page.click('#reader .rd-play'); // 아직 덩어리 하나만 그려진 때
  await sleep(100);
  const early = await page.evaluate(() => document.querySelectorAll('#reader [data-u]').length);
  const held = await page.evaluate(() => { const q = window.__idleQ; window.requestIdleCallback = window.__idleOrig; delete window.__idleQ; q.forEach((f) => window.requestIdleCallback(f, { timeout: 200 })); return q.length; });
  let guard = 0;
  while ((await page.textContent('#reader .rd-play')).trim() === '멈춤' && guard++ < 2500) {
    await page.evaluate(() => { const l = window.__sp.speaks.at(-1); window.__dwSpeech('end', l.id); });
    await sleep(8);
  }
  const r = await page.evaluate(() => ({ spoken: window.__sp.speaks.map((s) => s.t), units: [...document.querySelectorAll('#reader [data-u]')].map((e) => e.textContent.replace(/\s+/g, ' ').trim()) }));
  const from = r.units.indexOf(r.spoken[0]);
  check('long doc: only part was drawn when reading began', held > 0 && early > 0 && early < r.units.length, `${early}/${r.units.length} held=${held}`);
  check('long doc: reads every later paragraph in order, picking up chunks as they arrive', from >= 0 && r.spoken.length === r.units.length - from && r.spoken.every((t, i) => t === r.units[from + i]), `spoken=${r.spoken.length} units=${r.units.length} from=${from}`);
  check('long doc: stops by itself at the end', (await page.textContent('#reader .rd-play')).trim() === '읽어 주기');
  await ctx.close();
}
if (mine()) {
  // 아직 읽기 모드가 없는 Office 형식에서는 header reader가 없다
  for (const [file, as] of [['legacy-sheet.xls', 'XLS'], ['legacy-slides.ppt', 'PPT'], ['legacy-form.doc', 'DOC']]) {
    const { ctx, page } = await openWith(file);
    await sleep(500);
    check(`no header reader for ${as}`, !(await page.locator('#btn-reader').isVisible()));
    await ctx.close();
  }
  const f = path.join(outDir, 'pii.xlsx');
  writeFileSync(f, (await import('./ooxml-fixtures.mjs')).piiXlsx());
  const { ctx, page } = await openWith('pii.xlsx', { from: f });
  await sleep(500);
  check('no header reader for XLSX', !(await page.locator('#btn-reader').isVisible()));
  await ctx.close();
}

// ── AI에게 넘기기: 더보기 → 시트·미리 보기 가림·질문 바꾸기·복사하기 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.hwp');
  // 복사하기가 쓰는 clipboard를 시험 안에서 가짜로 받는다(보이는 글과 복사되는 글이 같은지 본다).
  await page.evaluate(() => {
    window.__copied = null;
    const nav = window.navigator;
    if (!nav.clipboard) Object.defineProperty(nav, 'clipboard', { value: {}, configurable: true });
    nav.clipboard.writeText = async (t) => { window.__copied = t; };
  });
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-act="preview"]', { timeout: 15000 });
  check('AI sheet opens from 더보기', (await page.locator('[data-act="preview"]').count()) === 1 && (await page.locator('button[data-q]').count()) === 3);
  await shot(page, 'ai-1-sheet');
  const preview0 = await page.textContent('[data-act="preview"]');
  check('AI preview hides the original number', !preview0.includes('900101-1234568') && !preview0.includes('123456-01-123456'), preview0.slice(0, 80));
  const notice = await page.textContent('[data-act="notice"]');
  const maskedN = Number(/(\d+)곳/.exec(notice)?.[1] ?? 0);
  check('AI notice counts masked spots (1+)', notice.includes('가렸어요') && maskedN >= 1, notice.trim());
  // 질문 행을 바꾸면 미리 보기 첫 줄이 그 질문 문장으로 바뀐다
  await page.click('button[data-q="deadline"]');
  await sleep(200);
  const preview1 = await page.textContent('[data-act="preview"]');
  check('AI preview first line follows the chosen question', preview1.split('\n')[0] === '이 문서의 기한과 준비물을 알려 줘.', preview1.split('\n').slice(0, 2).join(' | '));
  check('AI preview still masked after switching question', !preview1.includes('900101-1234568'), '');
  await page.click('button[data-act="copy"]');
  await page.waitForFunction(() => window.__copied !== null, null, { timeout: 5000 });
  const copied = await page.evaluate(() => window.__copied);
  const previewNow = await page.textContent('[data-act="preview"]');
  check('AI copy equals the visible preview', copied === previewNow, `copied=${String(copied).length} preview=${String(previewNow).length}`);
  await shot(page, 'ai-2-question');
  // 다른 앱으로 보내기: 파일이 아니라 글(text/plain)로 공유한다 — AI 앱은 .txt 파일(octet-stream)을 받지 않아
  // 공유 목록에 나오지 않던 결함의 회귀 시험. 보낸 글은 미리 보기와 같아야 한다.
  await page.evaluate(() => { window.__sharedTexts = 0; window.__sharedText = null; window.__sharedFiles = 0; });
  await page.click('button[data-act="send"]');
  await page.waitForFunction(() => window.__sharedTexts > 0 || window.__sharedFiles > 0, null, { timeout: 5000 }).catch(() => {});
  const sent = await page.evaluate(() => ({ n: window.__sharedTexts, files: window.__sharedFiles, text: window.__sharedText }));
  check('AI send shares the preview as text, not a file', sent.n === 1 && sent.files === 0 && sent.text === previewNow, JSON.stringify({ n: sent.n, files: sent.files, len: String(sent.text).length }));
  await ctx.close();
}
if (mine()) {
  // 글자가 없는 문서(그림만 PDF): 시트가 뜨지 않고 토스트로 알린다
  const pdf = await PDFDocument.create();
  const png = await pdf.embedPng(Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64'));
  for (let i = 0; i < 1; i++) { const pg = pdf.addPage([595, 842]); pg.drawImage(png, { x: 50, y: 300, width: 500, height: 400 }); }
  const f = path.join(outDir, 'ai-image-only.pdf');
  writeFileSync(f, Buffer.from(await pdf.save()));
  const { ctx, page } = await openWith('ai-image-only.pdf', { from: f });
  await sleep(500);
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await sleep(2500);
  check('AI image-only PDF: no preview sheet, toast explains', (await page.locator('[data-act="preview"]').count()) === 0 && ((await page.textContent('#toast')) ?? '').includes('이 문서에서는 글자를 읽지 못했어요'), (await page.textContent('#toast')) ?? '');
  await ctx.close();
}

// ── AI에게 넘기기 "파일로": [글로|파일로] 고르기 — 파일로는 문서 전체 PDF를 공유 화면으로 ──
if (mine()) {
  // 연결된 상태(여기서 물어보기 단추가 보이는지 본다) + print_doc 목이 끝낼 수 있게 기본 PDF 바이트
  const { ctx, page } = await openWith('pii-form.hwp', {
    aiStore: { provider: 'openai', format: 'openai', baseUrl: '', model: 'mock-model-a', hasKey: true },
    nativePdfB64: readFileSync(path.join(here, 'consent-nofield.pdf')).toString('base64'),
  });
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-act="mode"]', { timeout: 15000 });
  check('picker default is 글로 (aria-pressed)', (await page.getAttribute('button[data-mode="text"]', 'aria-pressed')) === 'true' && (await page.getAttribute('button[data-mode="file"]', 'aria-pressed')) === 'false');
  const segBox = await page.locator('.seg.mode-seg').boundingBox();
  const segFont = await page.evaluate(() => Number(getComputedStyle(document.querySelector('button[data-mode="text"]')).fontSize.replace('px', '')));
  check('mode seg row is 44pt tall with 16px labels (app seg pattern)', segBox && Math.round(segBox.height) >= 44 && segFont === 16, `h=${segBox?.height} font=${segFont}`);
  await page.waitForSelector('[data-act="preview"]', { timeout: 15000 });
  check('text mode unchanged: questions·preview·copy·ask visible', (await page.locator('[data-act="text-body"]').isVisible()) && (await page.locator('[data-act="copy"]').isVisible()) && (await page.locator('[data-act="ask"]').isVisible()));
  // 파일로로 바꾸면 질문·미리 보기 몸통이 숨고 복사·여기서 물어보기도 숨는다
  await page.click('button[data-mode="file"]');
  await sleep(200);
  check('file mode: text body hidden', !(await page.locator('[data-act="text-body"]').isVisible()));
  check('file mode: copy hidden, ask stays', !(await page.locator('[data-act="copy"]').isVisible()) && (await page.locator('[data-act="ask"]').isVisible()));
  const note = ((await page.textContent('[data-act="file-body"]')) ?? '').replace(/\s+/g, ' ');
  check('file mode: explains PDF·번호·직접 질문', note.includes('PDF') && note.includes('번호') && note.includes('직접'), note.trim().slice(0, 80));
  await shot(page, 'ai-3-filemode');
  // 다시 글로로 돌아오면 원래대로
  await page.click('button[data-mode="text"]');
  await sleep(200);
  check('back to text mode: questions·copy visible again', (await page.locator('[data-act="text-body"]').isVisible()) && (await page.locator('[data-act="copy"]').isVisible()));
  // 파일로 보내기: 보내기 전 점검 → 가리고 → <문서 이름>.pdf로 공유 한 번
  await page.click('button[data-mode="file"]');
  await sleep(150);
  await page.evaluate(() => { window.__sharedFiles = 0; window.__sharedTexts = 0; window.__sharedPath = null; window.__sharedName = null; window.__sharedMime = null; window.__printText = undefined; window.__heldPrint = 0; });
  await page.click('button[data-act="send"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 20000 });
  await shot(page, 'ai-4-file-f9');
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => (window.__sharedFiles ?? 0) >= 1, null, { timeout: 20000 });
  const sent = await page.evaluate(() => ({ path: window.__sharedPath, name: window.__sharedName, mime: window.__sharedMime, texts: window.__sharedTexts, files: window.__sharedFiles, print: window.__printText, held: window.__heldPrint }));
  check('file send shares as <doc>.pdf once, never as text', /pii-form\.pdf$/.test(String(sent.path)) && sent.name === 'pii-form.pdf' && sent.mime === 'application/pdf' && sent.texts === 0 && sent.files === 1, JSON.stringify({ path: sent.path, name: sent.name, mime: sent.mime, texts: sent.texts, files: sent.files }));
  check('file send was the held native PDF', sent.held === 1, String(sent.held));
  // HWP 인쇄 쪽은 SVG 글자가 한 자씩 놓여 사이에 공백이 끼므로 공백을 걷고 본다(가림과 같은 근거).
  const pt = String(sent.print ?? '').replace(/\s+/g, '');
  check('file send F9 masks the printed pages', !pt.includes('1234568') && !pt.includes('123456-01') && pt.includes('1******') && pt.includes('010-1234-5678'), `len=${pt.length}`);
  await sleep(300);
  check('file send success closes the sheet', await page.evaluate(() => document.getElementById('sheet').hidden));
  await ctx.close();
}

// ── AI에게 넘기기 "파일로": PDF 문서는 작업 사본을 그대로, 가린 뒤 보낸다 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.pdf');
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-act="mode"]', { timeout: 15000 });
  await page.click('button[data-mode="file"]');
  await sleep(150);
  await page.evaluate(() => { window.__sharedFiles = 0; window.__sharedTexts = 0; window.__sharedB64 = null; window.__sharedName = null; });
  await page.click('button[data-act="send"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 30000 });
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => (window.__sharedFiles ?? 0) >= 1, null, { timeout: 30000 });
  const name = await page.evaluate(() => window.__sharedName);
  check('PDF doc file send keeps the doc name', name === 'pii-form.pdf', String(name));
  const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
  const out = Buffer.from(await page.evaluate(() => window.__sharedB64), 'base64');
  const d = await pdfjs.getDocument({ data: new Uint8Array(out), useSystemFonts: true }).promise;
  let text = '';
  for (let i = 1; i <= d.numPages; i++) text += (await (await d.getPage(i)).getTextContent()).items.map((x) => x.str).join('');
  check('PDF doc file send is the masked working copy', text.trim() === '' && d.numPages === 1, `pages=${d.numPages} textLen=${text.length}`);
  await ctx.close();
}

// ── AI 연결: 설정 연결 → 읽기 요약 → 더보기 묻기. 목 네이티브(ai_*)로 키 없이 시험한다 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.hwp');
  const closeSheet = () => page.evaluate(() => document.getElementById('scrim').click());
  // 키 없이: 더보기 시트는 예전 그대로(여기서 물어보기 없음), 설정에는 AI 행만 보인다
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-act="preview"]', { timeout: 15000 });
  check('no-config: More AI sheet has no ask button', (await page.locator('[data-act="ask"]').count()) === 0);
  check('no-config: More AI notice is the old one', ((await page.textContent('[data-act="notice"]')) ?? '').includes('내 AI 앱으로'));
  await closeSheet();
  // 설정 → AI 연결 행(누구나 보임)
  await page.click('#btn-more');
  await page.click('[data-act="settings"]');
  await page.waitForSelector('[data-act="ai"]');
  check('no-config: settings shows AI row with key hint', ((await page.textContent('[data-act="ai"]')) ?? '').includes('키를 넣어 연결해요'));
  await closeSheet();
  // 읽기 화면에 [요약] 없음
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden])', { timeout: 15000 });
  check('no-config: no summary edge tab', await page.locator('#ai-sum-tab').isHidden());
  await page.click('#btn-reader');

  // 연결: OpenAI 고르기 → 키 넣기 → 연결 확인 → 모델 고르기 → 저장
  await page.click('#btn-more');
  await page.click('[data-act="settings"]');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-p]', { timeout: 5000 });
  check('connect: five providers offered', (await page.locator('[data-p]').count()) === 5);
  await page.click('[data-p="openai"]');
  await page.waitForSelector('#ai-key', { timeout: 5000 });
  check('connect: fixed base is readonly', await page.getAttribute('#ai-base', 'readonly') !== null);
  await page.fill('#ai-key', 'sk-test-key');
  check('connect: key state says entered', ((await page.textContent('#ai-key-state')) ?? '').includes('넣었어요'));
  await page.click('[data-act="check"]');
  await page.waitForSelector('[data-m="mock-model-a"]', { timeout: 10000 });
  // 연결 확인은 저장하지 않는다: 키는 [저장]까지 칸에 남고, 저장된 연결은 아직 없다.
  check('connect: key kept in the field until save', (await page.inputValue('#ai-key')) === 'sk-test-key');
  check('connect: check does not save', (await page.evaluate(async () => (await window.__TAURI_INTERNALS__.invoke('ai_config', {}))?.config ?? null)) === null);
  check('connect: key state says checked', ((await page.textContent('#ai-key-state')) ?? '').includes('확인했어요'));
  // 목록에서 모델을 누르면 바로 저장된다([저장]은 직접 입력용).
  await page.click('[data-m="mock-model-a"]');
  await page.waitForFunction(() => (document.getElementById('toast')?.textContent ?? '').includes('저장했어요'), null, { timeout: 10000 });
  check('connect: save toast', true);
  await page.waitForSelector('[data-ai-sub]', { timeout: 5000 });
  const sub = await page.textContent('[data-ai-sub]');
  check('connect: settings subtitle shows the model', sub.includes('OpenAI') && sub.includes('mock-model-a'), sub);
  check('connect: settings row is highlighted when connected', await page.locator('[data-ai-sub].ai-on-sub').count() === 1);
  await page.click('[data-act="ai"]');
  await page.waitForSelector('.ai-on', { timeout: 5000 });
  check('connect: connected card shows provider and model', ((await page.textContent('.ai-on')) ?? '').includes('mock-model-a'));
  await page.click('[data-act="change"]');
  await page.waitForSelector('[data-p]', { timeout: 5000 });
  check('connect: current provider marked in the list', await page.locator('[data-p="openai"].ai-current[aria-current="true"]').count() === 1);
  await closeSheet();

  // 읽기 요약: 확인 시트 → 진행 카드 → 읽기 화면 결과 카드. 보낸 글 = 보인 글.
  await page.click('#btn-reader');
  await page.waitForSelector('#reader:not([hidden])');
  await page.waitForSelector('#ai-sum-tab:not([hidden])', { timeout: 10000 });
  check('reader summary: edge tab shown from the start when connected', await page.locator('#ai-sum-tab').isVisible());
  await page.evaluate(() => { window.__aiDelay = 1200; });
  await page.click('#ai-sum-tab');
  await page.waitForSelector('#sheet [data-act="preview"]', { timeout: 15000 });
  const confirmPreview = await page.textContent('#sheet [data-act="preview"]');
  check('reader summary: confirm preview masks numbers', !confirmPreview.includes('900101-1234568') && !confirmPreview.includes('123456-01'), confirmPreview.slice(0, 60));
  check('reader summary: confirm sheet says summarize, not ask/send', ((await page.textContent('#sheet h2')) ?? '').includes('AI로 요약하기') && ((await page.textContent('#sheet [data-act="send"]')) ?? '').trim() === '요약하기');
  check('reader summary: sent text keeps spaces and line breaks', / [가-힣]/.test(confirmPreview) && confirmPreview.includes('\n'), confirmPreview.slice(0, 60));
  await page.click('#sheet [data-act="send"]');
  await sleep(700);
  check('reader summary: progress card for a slow answer', (await page.locator('.dw-progress').count()) >= 1);
  await page.locator('.dw-progress .pp-cancel').click();
  await sleep(2000);
  check('reader summary: cancel drops the late answer', await page.locator('#ai-sum-panel').isHidden());
  await page.evaluate(() => { window.__aiDelay = 0; });
  await page.click('#sheet [data-act="send"]');
  await page.waitForSelector('#ai-sum-panel.open', { timeout: 10000 });
  const sent = await page.evaluate(() => window.__aiSent);
  const shown = confirmPreview;
  check('reader summary: sent === shown', sent === shown, `sent=${String(sent).length} shown=${String(shown).length}`);
  check('reader summary: panel shows the answer', ((await page.textContent('#ai-sum-panel')) ?? '').includes('MOCK ANSWER'));
  check('reader summary: panel names the provider and model', ((await page.textContent('#ai-sum-panel')) ?? '').includes('mock-model-a'));
  check('reader summary: panel offers share', await page.locator('#ai-sum-panel [data-act="sum-share"]').isVisible());
  await page.click('#ai-sum-panel [data-act="sum-close"]');
  check('reader summary: panel collapses', await page.locator('#ai-sum-panel.open').count() === 0);
  check('reader summary: collapsed tab stays at the edge', await page.locator('#ai-sum-tab').isVisible() && (((await page.textContent('#ai-sum-tab')) ?? '').trim() === '요약') && (await page.getAttribute('#ai-sum-tab', 'aria-label')) === 'AI 요약' && (await page.locator('#ai-sum-tab svg').count()) === 1);
  await page.click('#ai-sum-tab');
  await page.waitForSelector('#ai-sum-panel.open');
  check('reader summary: edge tab reopens the same answer', ((await page.textContent('#ai-sum-panel .ai-sum-body')) ?? '').includes('MOCK ANSWER'));
  await closeSheet();
  await page.click('#btn-reader');

  // 문서를 닫았다가 다시 열면 저장된 요약이 묻지 않고 바로 열린다(새 요청 없음)
  const callsBefore = await page.evaluate(() => window.__aiChatCalls);
  await page.click('#btn-back');
  await page.waitForSelector('#home:not([hidden])');
  await page.click('#recents li .swipe-front');
  await page.waitForSelector('#viewer:not([hidden])');
  await sleep(2500);
  await page.click('#btn-reader');
  await page.waitForSelector('#ai-sum-tab:not([hidden])', { timeout: 10000 });
  await page.click('#ai-sum-tab');
  await page.waitForSelector('#ai-sum-panel.open', { timeout: 10000 });
  await sleep(2000);
  check('reopened doc: saved summary opens with no new request', (await page.evaluate(() => window.__aiChatCalls)) === callsBefore && await page.locator('#sheet').isHidden() && (((await page.textContent('#ai-sum-panel .ai-sum-body')) ?? '').includes('MOCK ANSWER')));
  // 다시 요약: 확인 시트 맨 위에 이미 받은 요약이 바뀐다는 한 줄이 붙는다
  const savedAtBefore = await page.evaluate(() => Object.values(JSON.parse(localStorage.getItem('dw.ai-summary.v1') ?? '{}'))[0]?.savedAt ?? 0);
  await page.click('#ai-sum-panel [data-act="sum-again"]');
  await page.waitForSelector('#sheet [data-act="preview"]', { timeout: 15000 });
  check('re-summary: confirm says the old summary will be replaced', ((await page.textContent('#sheet [data-act="renotice"]')) ?? '').includes('바꿔요'));
  // 그만두면 저장된 요약 그대로(새 요청 없음)
  await page.click('#sheet [data-act="cancel"]');
  await sleep(1500);
  check('re-summary: cancel keeps the saved summary', (await page.evaluate(() => window.__aiChatCalls)) === callsBefore && (((await page.textContent('#ai-sum-panel .ai-sum-body')) ?? '').includes('MOCK ANSWER')));
  // 보내면 갈아 끼운다
  await page.click('#ai-sum-panel [data-act="sum-again"]');
  await page.waitForSelector('#sheet [data-act="preview"]', { timeout: 15000 });
  await page.click('#sheet [data-act="send"]');
  await page.waitForFunction((n) => window.__aiChatCalls === n + 1, callsBefore, { timeout: 10000 });
  check('re-summary: asks again and replaces the saved text', ((await page.textContent('#ai-sum-panel .ai-sum-body')) ?? '').includes('MOCK ANSWER'));
  check('re-summary: saved date moves forward', (await page.evaluate(() => Object.values(JSON.parse(localStorage.getItem('dw.ai-summary.v1') ?? '{}'))[0]?.savedAt ?? 0)) >= savedAtBefore);
  await page.click('#ai-sum-panel [data-act="sum-close"]');
  await page.click('#btn-reader');

  // 더보기: [여기서 물어보기]가 답을 시트 안에 보여 준다. 보낸 글 = 보인 글.
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('#sheet [data-act="preview"]', { timeout: 15000 });
  check('More: ask button is primary when connected', (await page.locator('#sheet [data-act="ask"]').count()) === 1);
  const morePreview = await page.textContent('#sheet [data-act="preview"]');
  await page.click('#sheet [data-act="ask"]');
  await page.waitForSelector('#sheet .ai-card-body', { timeout: 10000 });
  check('More: in-app answer shown', ((await page.textContent('#sheet .ai-card-body')) ?? '').includes('MOCK ANSWER'));
  check('More: sent === shown', (await page.evaluate(() => window.__aiSent)) === morePreview, `len=${String(morePreview).length}`);
  await closeSheet();
  // 쪽 보기에서도 더보기 → AI 요약으로 옆 패널이 열린다(저장된 요약이라 묻지 않는다)
  await page.click('#btn-more');
  check('page view: More has an AI summary row when connected', (await page.locator('#sheet [data-act="ai-sum"]').count()) === 1);
  await page.click('#sheet [data-act="ai-sum"]');
  await page.waitForSelector('#ai-sum-panel.open', { timeout: 10000 });
  check('page view: summary panel opens without asking again', ((await page.textContent('#ai-sum-panel .ai-sum-body')) ?? '').includes('MOCK ANSWER') && (await page.locator('#reader').isHidden()));
  await page.click('#ai-sum-panel [data-act="sum-close"]');
  // 오류: auth면 키 확인 토스트
  await page.evaluate(() => { window.__aiMode = 'auth'; });
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('#sheet [data-act="preview"]', { timeout: 15000 });
  await page.click('#sheet [data-act="ask"]');
  await page.waitForFunction(() => (document.getElementById('toast')?.textContent ?? '').includes('키를 확인해 주세요'), null, { timeout: 10000 });
  check('More: auth error toast asks to check the key', true);
  await page.evaluate(() => { window.__aiMode = null; });
  await closeSheet();

  // 연결 끊기: 다시 예전 더보기로
  await page.click('#btn-more');
  await page.click('[data-act="settings"]');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('#sheet [data-act="clear"]', { timeout: 5000 });
  await page.click('#sheet [data-act="clear"]');
  await page.waitForFunction(() => (document.getElementById('toast')?.textContent ?? '').includes('연결을 끊었어요'), null, { timeout: 10000 });
  await closeSheet();
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('#sheet [data-act="preview"]', { timeout: 15000 });
  check('disconnect: ask button gone again', (await page.locator('#sheet [data-act="ask"]').count()) === 0);
  await closeSheet();
  await page.click('#btn-more');
  check('disconnect: summary row gone too', (await page.locator('#sheet [data-act="ai-sum"]').count()) === 0);
  await ctx.close();
}

// ── AI 확인 시트 글로·파일로: 파일로는 PDF를 첨부로, 막히면 시트 안에서 글로 보내기 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.hwp', {
    aiStore: { provider: 'openai', format: 'openai', baseUrl: '', model: 'mock-model-a', hasKey: true },
    nativePdfB64: readFileSync(path.join(here, 'consent-nofield.pdf')).toString('base64'),
  });
  await page.click('#btn-reader');
  await page.waitForSelector('#ai-sum-tab:not([hidden])', { timeout: 10000 });
  await page.click('#ai-sum-tab');
  await page.waitForSelector('#sheet [data-act="mode"]', { timeout: 15000 });
  check('summary confirm: picker default is 글로 with the old notice', (await page.getAttribute('#sheet button[data-mode="text"]', 'aria-pressed')) === 'true' && (await page.getAttribute('#sheet button[data-mode="file"]', 'aria-pressed')) === 'false' && ((await page.textContent('#sheet [data-act="notice"]')) ?? '').includes('보내져요 · 번호는 가렸어요'));
  check('summary confirm: text body shows the preview', await page.locator('#sheet [data-act="preview"]').isVisible());
  await page.click('#sheet button[data-mode="file"]');
  await sleep(150);
  check('summary confirm: file mode hides the text body, explains the PDF', !(await page.locator('#sheet [data-act="text-body"]').isVisible()) && ((await page.textContent('#sheet [data-act="file-body"]')) ?? '').includes('PDF'));
  await shot(page, 'aiask-1-filemode');
  // 파일로 보내기: 보내기 전 점검 → 가리고 → 첨부는 <문서>.pdf, 본문은 지시 한 줄(문서 글은 없다)
  await page.evaluate(() => { window.__aiAttachment = 'pending'; window.__aiSent = null; });
  await page.click('#sheet [data-act="send"]');
  await page.waitForSelector('#sheet [data-act="mask"]', { timeout: 20000 });
  await shot(page, 'aiask-2-f9');
  await page.click('#sheet [data-act="mask"]');
  await page.waitForFunction(() => window.__aiAttachment !== 'pending', null, { timeout: 20000 });
  const att = await page.evaluate(() => ({ att: window.__aiAttachment, sent: window.__aiSent }));
  check('summary file send attaches <doc>.pdf, message has no document text', att.att && att.att.name === 'pii-form.pdf' && String(att.sent).includes('요약해 주세요') && !String(att.sent).includes('900101'), JSON.stringify(att));
  await page.waitForSelector('#ai-sum-panel.open', { timeout: 15000 });
  check('summary file answer lands in the panel', ((await page.textContent('#ai-sum-panel')) ?? '').includes('MOCK ANSWER FILE'));
  // 마지막 모드 기억: 다시 요약하면 파일로부터 시작한다
  await page.click('#ai-sum-panel [data-act="sum-again"]');
  await page.waitForSelector('#sheet [data-act="mode"]', { timeout: 15000 });
  check('re-summary remembers file mode', (await page.getAttribute('#sheet button[data-mode="file"]', 'aria-pressed')) === 'true' && !(await page.locator('#sheet [data-act="text-body"]').isVisible()));
  // 파일 호출이 막혔을 때: file_unsupported·file_too_big·network는 시트 안 안내 + [글로 보내기]
  const failCases = [['file_unsupported', '글로 보내 보세요'], ['file_too_big', '너무 커요'], ['network', '연결을 확인해 주세요']];
  for (const [fail, msg] of failCases) {
    if (fail !== 'file_unsupported') {
      // 앞 단계의 글로 보내기가 마지막 모드로 기억돼 글로로 열린다 — 다시 파일로
      await page.click('#sheet button[data-mode="file"]');
      await sleep(150);
    }
    await page.evaluate((f) => { window.__aiFail = f; window.__aiAttachment = null; }, fail);
    await page.click('#sheet [data-act="send"]');
    await page.waitForSelector('#sheet [data-act="mask"]', { timeout: 20000 });
    await page.click('#sheet [data-act="mask"]');
    await page.waitForSelector('#sheet [data-act="errnote"]', { timeout: 20000 });
    check(`${fail}: sheet shows the reason with 글로 보내기`, ((await page.textContent('#sheet [data-act="errnote"]')) ?? '').includes(msg) && ((await page.textContent('#sheet [data-act="send"]')) ?? '').trim() === '글로 보내기', '');
    await shot(page, `aiask-3-${fail}`);
    await page.evaluate(() => { window.__aiFail = null; window.__aiAttachment = 'pending'; }); // 실패는 파일 호출에만 강제한다 — 글로 보내기는 성공해야
    await page.click('#sheet [data-act="send"]'); // 글로 보내기: 글 꾸러미로 바로 보낸다
    await page.waitForFunction(() => window.__aiAttachment === null, null, { timeout: 20000 }); // 글 호출에는 첨부가 없다
    await page.waitForSelector('#ai-sum-panel.open', { timeout: 15000 });
    const sent2 = await page.evaluate(() => ({ sent: window.__aiSent, att: window.__aiAttachment }));
    check(`${fail}: 글로 보내기 sends the document text, not a file`, sent2.att === null && String(sent2.sent).length > 80 && !String(sent2.sent).includes('요약해 주세요'), `len=${String(sent2.sent).length}`);
    await page.click('#ai-sum-panel [data-act="sum-again"]');
    await page.waitForSelector('#sheet [data-act="mode"]', { timeout: 15000 });
  }
  await page.evaluate(() => { window.__aiFail = null; });
  // auth: 파일 호출이어도 토스트뿐이다(대체 단추가 뜨지 않는다)
  await page.click('#sheet button[data-mode="file"]');
  await sleep(150);
  await page.evaluate(() => { window.__aiMode = 'auth'; });
  await page.click('#sheet [data-act="send"]');
  await page.waitForSelector('#sheet [data-act="mask"]', { timeout: 20000 });
  await page.click('#sheet [data-act="mask"]');
  await page.waitForFunction(() => (document.getElementById('toast')?.textContent ?? '').includes('키를 확인해 주세요'), null, { timeout: 20000 });
  check('auth: toast only — no fallback, sheet stays closed', (await page.locator('#sheet [data-act="errnote"]').count()) === 0 && await page.locator('#sheet').isHidden());
  await page.evaluate(() => { window.__aiMode = null; });
  // 만들기 그만두기: 시트가 그대로 남는다(고른 파일 모드 유지)
  await page.click('#ai-sum-panel [data-act="sum-again"]');
  await page.waitForSelector('#sheet [data-act="mode"]', { timeout: 15000 });
  await page.click('#sheet button[data-mode="file"]');
  await sleep(150);
  await page.click('#sheet [data-act="send"]');
  await page.waitForSelector('#sheet [data-act="mask"]', { timeout: 20000 });
  await page.click('#sheet [data-act="cancel"]'); // F9의 그만두기
  await page.waitForSelector('#sheet [data-act="mode"]', { timeout: 10000 });
  check('build cancel reopens the sheet in file mode', (await page.getAttribute('#sheet button[data-mode="file"]', 'aria-pressed')) === 'true' && !(await page.locator('#sheet [data-act="text-body"]').isVisible()) && (await page.locator('#sheet [data-act="errnote"]').count()) === 0);
  await ctx.close();
}

// ── 넘기기도 파일로 물어보기: 질문은 두 갈래, 막히면 미리 보기와 함께 글로 보내기 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.hwp', {
    aiStore: { provider: 'openai', format: 'openai', baseUrl: '', model: 'mock-model-a', hasKey: true },
    nativePdfB64: readFileSync(path.join(here, 'consent-nofield.pdf')).toString('base64'),
  });
  const closeSheet = () => page.evaluate(() => document.getElementById('scrim').click());
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-act="mode"]', { timeout: 15000 });
  await page.click('button[data-mode="file"]');
  await sleep(150);
  check('handoff file mode: questions and ask stay, copy hides', (await page.locator('button[data-q]').count()) === 3 && (await page.locator('[data-act="ask"]').isVisible()) && !(await page.locator('[data-act="copy"]').isVisible()));
  await shot(page, 'handoff-1-filemode');
  // 파일로 물어보기: 점검 → 가리고 → 첨부는 .pdf, 본문은 질문 한 줄(문서 글 없음)
  await page.evaluate(() => { window.__aiAttachment = 'pending'; window.__aiSent = null; });
  await page.click('[data-act="ask"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 20000 });
  await page.click('[data-act="mask"]');
  await page.waitForFunction(() => window.__aiAttachment !== 'pending', null, { timeout: 20000 });
  const hAtt = await page.evaluate(() => ({ att: window.__aiAttachment, sent: window.__aiSent }));
  check('handoff ask file: .pdf attached, message is the question only', hAtt.att && /\.pdf$/.test(hAtt.att.name) && String(hAtt.sent).includes('요약해 줘') && !String(hAtt.sent).includes('900101'), JSON.stringify(hAtt));
  await page.waitForSelector('#sheet .ai-card-body', { timeout: 15000 });
  check('handoff file ask answer shown in the sheet', ((await page.textContent('#sheet .ai-card-body')) ?? '').includes('MOCK ANSWER FILE'));
  await closeSheet();
  // 파일이 막히면: 안내 줄 + 미리 보기가 돌아오고 [글로 보내기]는 보인 글을 그대로 보낸다
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-act="mode"]', { timeout: 15000 });
  await page.click('button[data-mode="file"]');
  await sleep(150);
  await page.evaluate(() => { window.__aiFail = 'file_unsupported'; window.__aiAttachment = null; });
  await page.click('[data-act="ask"]');
  await page.waitForSelector('[data-act="mask"]', { timeout: 20000 });
  await page.click('[data-act="mask"]');
  await page.waitForSelector('#sheet [data-act="errnote"]', { timeout: 20000 });
  const morePreview = await page.textContent('#sheet [data-act="preview"]');
  check('handoff fallback: reason shown, preview back with 글로 보내기', ((await page.textContent('#sheet [data-act="errnote"]')) ?? '').includes('글로 보내 보세요') && (morePreview ?? '').includes('---') && ((await page.textContent('#sheet [data-act="ask"]')) ?? '').trim() === '글로 보내기');
  await shot(page, 'handoff-2-fallback');
  check('handoff fallback: has a visible cancel', await page.locator('#sheet [data-act="cancel"]').isVisible());
  await page.evaluate(() => { window.__aiFail = null; window.__aiAttachment = 'pending'; });
  await page.click('#sheet [data-act="ask"]'); // 글로 보내기
  await page.waitForFunction(() => window.__aiAttachment === null, null, { timeout: 20000 });
  const hSent = await page.evaluate(() => ({ sent: window.__aiSent, att: window.__aiAttachment }));
  check('handoff 글로 보내기 sends exactly what the preview showed', hSent.att === null && hSent.sent === morePreview, `len=${String(hSent.sent ?? '').length}`);
  await page.waitForSelector('#sheet .ai-card-body', { timeout: 15000 });
  await closeSheet();
  await ctx.close();
}

// ── 연결 안 됨: 두 갈래에서 모두 물어보기 단추가 없다 ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.hwp', {
    nativePdfB64: readFileSync(path.join(here, 'consent-nofield.pdf')).toString('base64'),
  });
  const closeSheet = () => page.evaluate(() => document.getElementById('scrim').click());
  await page.click('#btn-more');
  await page.click('[data-act="ai"]');
  await page.waitForSelector('[data-act="mode"]', { timeout: 15000 });
  check('not connected: no ask button in text mode', (await page.locator('[data-act="ask"]').count()) === 0);
  await page.click('button[data-mode="file"]');
  await sleep(150);
  check('not connected: no ask button in file mode either', (await page.locator('[data-act="ask"]').count()) === 0);
  check('not connected: file mode hides the question rows (nothing would use them)', !(await page.locator('button[data-q]').first().isVisible()));
  await closeSheet();
  await ctx.close();
}

// ── 아래 캡슐 맞추기: 320/360/390/430px에서 삐져나가지 않고, 넘친 단추는 더보기 맨 위로 ──
if (mine()) {
  const capsuleFit = (page) => page.evaluate(() => {
    const cap = document.getElementById('capsule');
    return {
      scroll: cap.scrollWidth, client: cap.clientWidth,
      hidden: [...cap.querySelectorAll('.cap')].filter((b) => b.hidden).map((b) => b.id),
      more: !document.getElementById('btn-more').hidden,
    };
  });
  const overflowRows = (page) => page.$$eval('#sheet [data-overflow]', (rs) => rs.map((r) => r.dataset.overflow));
  for (const w of [320, 360, 390, 430]) {
    const { ctx, page } = await openWith('field-trip-form.hwp', { width: w });
    await sleep(1200); // 글꼴·맞춤이 끝날 때까지
    const fit = await capsuleFit(page);
    check(`capsule fits at ${w}px`, fit.scroll <= fit.client + 1, `${fit.scroll}/${fit.client} hidden=${fit.hidden}`);
    check(`More stays visible at ${w}px`, fit.more);
    await page.click('#btn-more');
    await page.waitForSelector('#sheet:not([hidden]) [data-act="find"]');
    const rows = await overflowRows(page);
    check(`overflow rows match at ${w}px`, JSON.stringify(rows) === JSON.stringify(fit.hidden), `${JSON.stringify(rows)} vs ${JSON.stringify(fit.hidden)}`);
    if (rows.includes('btn-share')) {
      await page.click('#sheet [data-overflow="btn-share"]');
      await page.waitForSelector('#sheet:not([hidden]) h2');
      check(`overflow share works at ${w}px`, ((await page.textContent('#sheet h2')) ?? '').includes('보내기'));
      // 보내기 단추는 시트 아래에 늘 보인다(밀지 않고 엄지가 닿는다).
      {
        const go = await page.locator('#sheet .sheet-foot [data-act="send"]').boundingBox();
        const vh = await page.evaluate(() => window.innerHeight);
        check(`pinned 보내기 visible at ${w}px`, !!go && go.y >= 0 && go.y + go.height <= vh);
      }
      await page.evaluate(() => document.getElementById('scrim').click());
    } else {
      await page.evaluate(() => document.getElementById('scrim').click());
    }
    await ctx.close();
  }
  // 320px에서는 글자가 긴 언어에서도 삐져나가지 않는다(ko는 위에서 봄)
  for (const locale of ['en-US', 'de-DE', 'vi-VN']) {
    const { ctx, page } = await openWith('field-trip-form.hwp', { width: 320, locale });
    await sleep(1200);
    const fit = await capsuleFit(page);
    check(`capsule fits at 320px (${locale})`, fit.scroll <= fit.client + 1, `${fit.scroll}/${fit.client} hidden=${fit.hidden}`);
    await page.click('#btn-more');
    await page.waitForSelector('#sheet:not([hidden]) [data-act="find"]');
    const rows = await overflowRows(page);
    check(`overflow rows match at 320px (${locale})`, JSON.stringify(rows) === JSON.stringify(fit.hidden), `${JSON.stringify(rows)} vs ${JSON.stringify(fit.hidden)}`);
    if (rows.includes('btn-share')) {
      await page.click('#sheet [data-overflow="btn-share"]');
      await page.waitForSelector('#sheet:not([hidden]) #send-name');
      // 보내기 단추는 시트 아래에 늘 보인다(밀지 않고 엄지가 닿는다).
      {
        const go = await page.locator('#sheet .sheet-foot [data-act="send"]').boundingBox();
        const vh = await page.evaluate(() => window.innerHeight);
        check(`pinned 보내기 visible at 320px (${locale})`, !!go && go.y >= 0 && go.y + go.height <= vh);
      }
      check(`overflow share works at 320px (${locale})`, true);
    }
    await page.evaluate(() => document.getElementById('scrim').click());
    await ctx.close();
  }
}

// ── 글자 크기(Q5): --fs 2배에서 앱 글자가 잘리지 않는다(FAB·머리줄·도구·시트 줄) ──
if (mine()) {
  const noClip = (page, sel) => page.$$eval(sel, (els) => els.length > 0 && els.every((el) => el.scrollHeight <= el.clientHeight + 1));
  const { ctx, page } = await openWith('consent-checkbox.hwp');
  await page.click('#btn-back');
  await sleep(400);
  await page.evaluate(() => document.documentElement.style.setProperty('--fs', '2'));
  await sleep(300);
  check('--fs 2: FAB label not clipped', await noClip(page, '.fab'));
  const fabH = Math.round((await page.locator('.fab').boundingBox()).height);
  check('--fs 2: FAB grows past 56px', fabH > 56, `${fabH}px`);
  check('--fs 2: home row name not clipped', await noClip(page, '#recents .name'));
  await shot(page, 'fs2-1-home');
  await page.click('#recents li .swipe-front');
  await sleep(2500);
  check('--fs 2: top bar title not clipped', await noClip(page, '#doc-name'));
  // 더 보기 시트는 편집 모드에서 캡슐이 숨으므로 편집에 들어가기 전에 본다
  await page.click('#btn-more');
  await page.waitForSelector('#sheet:not([hidden]) .row');
  check('--fs 2: sheet rows not clipped', await noClip(page, '#sheet .row'));
  await shot(page, 'fs2-2-sheet');
  await page.evaluate(() => document.getElementById('scrim').click());
  await sleep(400);
  await page.click('#btn-edit');
  await sleep(600);
  check('--fs 2: tool labels not clipped', await noClip(page, '.tool'));
  await shot(page, 'fs2-3-edit');
  await ctx.close();
}

// ── 쪽 정리: 가짜 스캔 3쪽 → 옮기기·빼기·되돌리기 → [PDF 만들기] → 2쪽 PDF가 새 순서로 열린다 ──
// 네이티브 카메라는 invoke 목(scan_document/scan_read/scan_clean), OCR·펴기는 창 문풀(window.__dwScanNative)로 갈아 낀다.
// 임의 접근 대기는 모두 단언 대상 그 자체를 기다리는 waitForSelector·waitForFunction으로 한다.
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true });
  // 합성 스캔 3장(600×800 JPEG, 코드로 생성): 쪽마다 다른 바탕색(빨강·초록·파랑) + 흰 큰 번호.
  // 결과 PDF에서 그림을 꺼내 바탕색 픽셀로 쪽 순서를 확인한다.
  await page.evaluate(() => {
    const mk = (css, label) => {
      const c = document.createElement('canvas'); c.width = 600; c.height = 800;
      const g = c.getContext('2d');
      g.fillStyle = css; g.fillRect(0, 0, 600, 800);
      g.fillStyle = '#ffffff'; g.font = '700 220px sans-serif'; g.textAlign = 'center'; g.textBaseline = 'middle';
      g.fillText(label, 300, 400);
      return c.toDataURL('image/jpeg', 0.9).split(',')[1];
    };
    window.__scanJpegs = {
      '/tmp/dw-scan-1.jpg': mk('#cc3333', '1'),
      '/tmp/dw-scan-2.jpg': mk('#33aa44', '2'),
      '/tmp/dw-scan-3.jpg': mk('#3366cc', '3'),
    };
    // 네이티브 계약 가짜: OCR은 줄 하나를 돌려주고, 펴기는 못 편다(스텁과 같이 null → 조용히 원본).
    // 정밀 펴기 파일은 없는 상태(나머지 셋도 갖춘다).
    window.__ocrPaths = [];
    window.__dwScanNative = {
      ocrPage: async (p) => { window.__ocrPaths.push(p); return [{ text: '가나다 스캔 글줄', x: 0.08, y: 0.06, w: 0.6, h: 0.045 }]; },
      dewarpPage: async () => null,
      preciseModelStatus: async () => ({ installed: false, bytes: 0 }),
      preciseModelDownload: async () => false,
      preciseModelDelete: async () => {},
    };
  });
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  const cellAt = (pos) => page.locator('.scanrv-cell').nth(pos - 1); // 화면 번호(지금 자리)로 찾는다
  const nums = () => page.$$eval('.scanrv-num', (els) => els.map((e) => e.textContent)); // 지금 자리 번호
  const capNs = () => page.$$eval('.scanrv-cell', (els) => els.map((e) => e.dataset.n)); // 촬영 번호(내부 표식)
  check('review screen shows 3 captured pages', (await page.locator('.scanrv-cell').count()) === 3);
  check('review screen title is 쪽 정리', (await page.textContent('.scanrv-title')) === '쪽 정리');
  check('cards show positions 1..N in capture order at first', JSON.stringify(await nums()) === '["1","2","3"]' && JSON.stringify(await capNs()) === '["1","2","3"]', JSON.stringify(await nums()));
  check('[PDF 만들기] is enabled with pages', !(await page.isDisabled('.scanrv-make')));
  check('end pages have their impossible move disabled', (await cellAt(1).locator('[data-act="earlier"]').isDisabled()) && (await cellAt(3).locator('[data-act="later"]').isDisabled()));
  // 제품 규칙: 정리 화면의 누르는 것들은 44px 이상
  const heights = await page.evaluate(() =>
    [...document.querySelectorAll('.scanrv-bar button, .scanrv-ops button, .scanrv-switch')]
      .map((b) => Math.round(b.getBoundingClientRect().height)));
  check('review touch targets are 44px or taller', heights.every((h) => h >= 44), JSON.stringify(heights));
  await shot(page, 'scan-1-review-light');
  await page.evaluate(() => { document.documentElement.dataset.mode = 'dark'; });
  await sleep(200);
  await shot(page, 'scan-2-review-dark');
  await page.evaluate(() => { delete document.documentElement.dataset.mode; });
  // 휜 종이 펴기: 파일이 없으면 받기 시트가 뜨고, [취소]는 스위치를 끈다(기억도 끔)
  check('dewarp helper line is shown', ((await page.textContent('.scanrv-help')) ?? '').includes('평평하게'));
  await page.click('.scanrv-switch');
  await page.waitForSelector('.scanrv-switch-box:checked');
  await page.waitForSelector('.scanrv-dl:not([hidden])');
  check('switch-on without the model opens the download sheet', await page.locator('.scanrv-dl').isVisible());
  await page.click('.scanrv-dl [data-act="cancel"]');
  await page.locator('.scanrv-dl').waitFor({ state: 'hidden', timeout: 5000 });
  check('[취소] turns the switch back off', !(await page.locator('.scanrv-switch-box').isChecked()));
  check('declined choice is remembered as off', (await page.evaluate(() => localStorage.getItem('dw.scanDewarp'))) === '0');
  check('pages keep originals when dewarp is off (quiet fallback)', (await page.locator('.scanrv-cell').count()) === 3);
  // 옮기기: 지금 2번 자리(촬영 2쪽)를 맨 앞으로 — 화면 번호는 자리를 다시 매긴다
  await cellAt(2).locator('[data-act="earlier"]').click();
  await page.waitForFunction(() => document.querySelector('.scanrv-cell')?.dataset.n === '2', null, { timeout: 5000 });
  check('the page at position 2 moved to the front (capture order 2,1,3)', JSON.stringify(await capNs()) === '["2","1","3"]', JSON.stringify(await capNs()));
  check('cards renumber to current positions, first reads 1', JSON.stringify(await nums()) === '["1","2","3"]', JSON.stringify(await nums()));
  check('aria-labels follow current positions', (await cellAt(1).locator('[data-act="remove"]').getAttribute('aria-label')) === '1쪽 빼기');
  // 빼기 → 되돌리기 → 다시 빼기(빼기 알림은 뺐을 때 자리를 말한다)
  await cellAt(2).locator('[data-act="remove"]').click(); // 지금 2번 자리 = 촬영 1쪽
  await page.waitForSelector('.scanrv-undobar:not([hidden])');
  check('removing position 2 names the position, not the capture number',
    (await page.locator('.scanrv-cell').count()) === 2 && ((await page.textContent('.scanrv-undo-msg')) ?? '').includes('2쪽을 뺐어요'));
  check('remaining cards renumber (captures 2,3)', JSON.stringify(await capNs()) === '["2","3"]' && JSON.stringify(await nums()) === '["1","2"]', JSON.stringify(await nums()));
  await shot(page, 'scan-3-removed');
  await page.click('.scanrv-undo-btn');
  await page.waitForFunction(() => document.querySelectorAll('.scanrv-cell').length === 3, null, { timeout: 5000 });
  check('undo restores the removed page in place (captures 2,1,3)', JSON.stringify(await capNs()) === '["2","1","3"]', JSON.stringify(await capNs()));
  check('undo bar hides after undo', await page.locator('.scanrv-undobar').isHidden());
  await cellAt(3).locator('[data-act="remove"]').click(); // 지금 3번 자리 = 촬영 3쪽
  await page.waitForFunction(() => document.querySelectorAll('.scanrv-cell').length === 2, null, { timeout: 5000 });
  check('removed again: 2 pages kept', (await page.locator('.scanrv-cell').count()) === 2);
  // [PDF 만들기]: 남긴 2쪽이 새 순서로 PDF가 되어 열린다
  await page.click('.scanrv-make');
  await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
  await sleep(2500);
  check('review screen is gone after [PDF 만들기]', (await page.locator('#scan-review').count()) === 0);
  check('scan PDF opens with the scan name', ((await page.textContent('#doc-name')) ?? '').includes('스캔_'));
  check('OCR ran once per kept page', (await page.evaluate(() => window.__ocrPaths.length)) === 2, String(await page.evaluate(() => window.__ocrPaths.length)));
  const bytes = await savedBytes(page);
  writeFileSync(path.join(outDir, 'scan-saved.pdf'), bytes);
  const pdflib = await import('pdf-lib');
  const d = await pdflib.PDFDocument.load(bytes);
  check('scan PDF has 2 pages', d.getPageCount() === 2, String(d.getPageCount()));
  const jpegs = [];
  for (const p of d.getPages()) {
    const xo = p.node.Resources().lookup(pdflib.PDFName.of('XObject'), pdflib.PDFDict);
    jpegs.push(Buffer.from(d.context.lookup(xo.entries()[0][1]).contents));
  }
  const px = await page.evaluate(async (b64s) => {
    const out = [];
    for (const b64 of b64s) {
      const bmp = await createImageBitmap(await (await fetch('data:image/jpeg;base64,' + b64)).blob());
      const c = document.createElement('canvas'); c.width = bmp.width; c.height = bmp.height;
      const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
      out.push(Array.from(g.getImageData(Math.round(bmp.width * 0.12), Math.round(bmp.height * 0.12), 1, 1).data.slice(0, 3)));
    }
    return out;
  }, jpegs.map((b) => b.toString('base64')));
  const dom = ([r, g, b]) => (g > r + 20 && g > b + 20 ? 'green' : r > g + 20 && r > b + 20 ? 'red' : b > r + 20 && b > g + 20 ? 'blue' : `?${r},${g},${b}`);
  check('PDF pages are in the new order (green then red)', px.length === 2 && dom(px[0]) === 'green' && dom(px[1]) === 'red', JSON.stringify(px.map(dom)));
  const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
  const doc = await pdfjs.getDocument({ data: new Uint8Array(bytes), useSystemFonts: true }).promise;
  const tc = (await (await doc.getPage(1)).getTextContent()).items.map((i) => i.str).join('');
  check('fake OCR line became invisible text on page 1', tc.includes('가나다 스캔 글줄'), tc.slice(0, 60));
  check('scan_clean ran after the flow', (await page.evaluate(() => window.__scanCleaned ?? 0)) >= 1);
  // [취소]: 한 번 묻고, [계속 정리]는 화면에 남고, [버리기]는 스캔 전체를 버린다.
  // 하드웨어 뒤로(MainActivity → window.__dwBack)는 [취소]와 같다.
  await page.click('#btn-back');
  await sleep(400);
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  check('switch remembers the declined choice when reopened', (await page.locator('.scanrv-switch-box').isChecked()) === false);
  // 끈 채로 저장됐으므로 펴기가 돌지 않고 진행 카드도 뜨지 않는다.
  await page.waitForFunction(() => !document.querySelector('.dw-progress'), null, { timeout: 20000 });
  check('hardware back is handled (app stays open)', await page.evaluate(() => window.__dwBack())); // [취소]처럼 묻는다
  await page.waitForSelector('.scanrv-sheet:not([hidden])');
  check('hardware back acts like [취소] and asks once', ((await page.textContent('.scanrv-sheet-title')) ?? '').includes('3쪽을 버릴까요'));
  await page.evaluate(() => window.__dwBack()); // 다시 뒤로: 묻기만 닫는다
  await page.waitForFunction(() => document.querySelector('.scanrv-sheet')?.hidden === true, null, { timeout: 5000 });
  check('back on the question closes only the question (scan stays)', await page.locator('#scan-review').isVisible());
  await page.click('.scanrv-cancel');
  await page.waitForSelector('.scanrv-sheet:not([hidden])');
  check('cancel button asks the same question', ((await page.textContent('.scanrv-sheet-title')) ?? '').includes('3쪽을 버릴까요'));
  await page.click('[data-act="keep"]');
  await page.waitForFunction(() => document.querySelector('.scanrv-sheet')?.hidden === true, null, { timeout: 5000 });
  check('[계속 정리] stays on the review screen', await page.locator('#scan-review').isVisible());
  await page.click('.scanrv-cancel');
  await page.waitForSelector('.scanrv-sheet:not([hidden])');
  await page.click('[data-act="discard"]');
  await page.waitForSelector('#home:not([hidden])', { timeout: 15000 });
  check('[버리기] discards the scan and cleans up',
    (await page.locator('#scan-review').count()) === 0 && (await page.evaluate(() => window.__scanCleaned ?? 0)) >= 2);
  await ctx.close();
}

// ── 정밀 펴기: 스위치 하나(정밀만), 받기 시트·진행, 쪽 판정(원본 되돌림), 설정의 지우기 행 ──
// 가짜 네이티브: 정밀로 펴면 .flat.jpg 경로를 돌려주고(어두운 같은 색 판). 받기·지우기는 창 상태로 흉내 낸다.
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true });
  await page.evaluate(() => {
    const mk = (css, label) => {
      const c = document.createElement('canvas'); c.width = 600; c.height = 800;
      const g = c.getContext('2d');
      g.fillStyle = css; g.fillRect(0, 0, 600, 800);
      g.fillStyle = '#ffffff'; g.font = '700 220px sans-serif'; g.textAlign = 'center'; g.textBaseline = 'middle';
      g.fillText(label, 300, 400);
      return c.toDataURL('image/jpeg', 0.9).split(',')[1];
    };
    window.__scanJpegs = {
      '/tmp/dw-scan-1.jpg': mk('#cc3333', '1'),
      '/tmp/dw-scan-2.jpg': mk('#33aa44', '2'),
      '/tmp/dw-scan-3.jpg': mk('#3366cc', '3'),
      // 정밀로 편 모습(가짜): 같은 색의 어두운 판 — 판정이 원본을 살리면 밝은 원본 픽셀이 남는다
      '/tmp/dw-scan-1.flat.jpg': mk('#551111', '1'),
      '/tmp/dw-scan-2.flat.jpg': mk('#115522', '2'),
      '/tmp/dw-scan-3.flat.jpg': mk('#111155', '3'),
    };
    window.__preciseInstalled = false;
    window.__preciseDownloadOk = true;
    window.__dewarpCalls = []; // [경로, 방식] 기록
    window.__ocrCalls = [];
    window.__ocrMap = {}; // 경로 → 글줄(없으면 기본 줄 하나)
    window.__dwScanNative = {
      ocrPage: async (p) => {
        window.__ocrCalls.push(p);
        return window.__ocrMap[p] ?? [{ text: '가나다 스캔 글줄', x: 0.08, y: 0.06, w: 0.6, h: 0.045 }];
      },
      dewarpPage: async (p, mode) => {
        window.__dewarpCalls.push([p, mode]);
        return mode === 'precise' ? p.replace('.jpg', '.flat.jpg') : null;
      },
      preciseModelStatus: async () => ({ installed: window.__preciseInstalled, bytes: 31_600_799 }), // uvdoc_grid.onnx 실제 크기
      preciseModelDownload: async (onProgress) => {
        if (!window.__preciseDownloadOk) return false;
        const size = 31_600_799; // 1024 단위로는 30MiB — 화면은 안내 문구와 같은 10진 32MB여야 한다
        for (let got = 0; got < size + 1e6; got += 1e6) { await new Promise((r) => setTimeout(r, 40)); onProgress(Math.min(got, size), size); }
        window.__preciseInstalled = true;
        return true;
      },
      preciseModelDelete: async () => { window.__preciseInstalled = false; },
    };
  });
  // 스위치 하나뿐: 방식 고르기가 없고, 처음엔 꺼져 있다
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  check('no mode choice is shown', (await page.locator('.scanrv-modes').count()) === 0);
  check('switch starts off on a fresh scan', !(await page.locator('.scanrv-switch-box').isChecked()));
  check('helper line is the single static line',
    ((await page.textContent('.scanrv-help')) ?? '') === '켜면 휘어진 종이를 평평하게 펴요. 이상하면 끄세요.');
  const switchHeight = await page.evaluate(() => Math.round(document.querySelector('.scanrv-switch').getBoundingClientRect().height));
  check('switch target is 44px or taller', switchHeight >= 44, String(switchHeight));
  await shot(page, 'scanp-1-switch-light');
  await page.evaluate(() => { document.documentElement.dataset.mode = 'dark'; });
  await sleep(200);
  await shot(page, 'scanp-2-switch-dark');
  await page.evaluate(() => { delete document.documentElement.dataset.mode; });
  // 스위치를 켠다(파일이 없다) → 받기 시트(단추는 [받기]·[취소])
  await page.click('.scanrv-switch');
  await page.waitForSelector('.scanrv-switch-box:checked');
  await page.waitForSelector('.scanrv-dl:not([hidden])');
  check('switch-on without the file opens the download sheet', await page.locator('.scanrv-dl').isVisible());
  check('sheet title matches the spec', ((await page.textContent('.scanrv-dl h2')) ?? '') === '정밀 펴기를 쓰려면 파일을 한 번 받아야 해요');
  const dlBody = (await page.textContent('.scanrv-dl .scanrv-sheet-body')) ?? '';
  check('sheet body has the two spec lines',
    dlBody.includes('크기는 32MB예요') && dlBody.includes('와이파이') && dlBody.includes('이 폰 안에서만') && dlBody.includes('어디로도 보내지 않아요'), dlBody.trim().slice(0, 80));
  check('sheet buttons are 받기·취소',
    ((await page.textContent('.scanrv-dl [data-act="get"]')) ?? '') === '받기' && ((await page.textContent('.scanrv-dl [data-act="cancel"]')) ?? '') === '취소');
  await shot(page, 'scanp-3-dlsheet-light');
  await page.evaluate(() => { document.documentElement.dataset.mode = 'dark'; });
  await sleep(200);
  await shot(page, 'scanp-4-dlsheet-dark');
  await page.evaluate(() => { delete document.documentElement.dataset.mode; });
  // [취소]: 시트가 닫히고 스위치가 꺼진다(기억도 꺼짐, 옛 방식 값은 남지 않는다)
  await page.click('.scanrv-dl [data-act="cancel"]');
  await page.locator('.scanrv-dl').waitFor({ state: 'hidden', timeout: 5000 });
  check('[취소] closes the sheet and turns the switch back off',
    !(await page.locator('.scanrv-switch-box').isChecked())
    && (await page.evaluate(() => localStorage.getItem('dw.scanDewarp'))) === '0'
    && (await page.evaluate(() => localStorage.getItem('dw.scanDewarpMode'))) === null);
  // [받기]: 진행 카드 "n / 32MB" → 성공하면 남긴 쪽을 정밀로 편다
  await page.click('.scanrv-switch');
  await page.waitForSelector('.scanrv-dl:not([hidden])');
  await page.click('.scanrv-dl [data-act="get"]');
  await page.locator('.scanrv-dl').waitFor({ state: 'hidden', timeout: 5000 });
  await page.waitForSelector('.dw-progress', { timeout: 5000 });
  check('download card title', ((await page.textContent('.dw-progress .lc-line')) ?? '') === '정밀 펴기 파일을 받는 중');
  const dlCount = await page.textContent('.dw-progress .lc-size');
  check('download card shows whole MB of 32', /\/32MB/.test(dlCount ?? ''), dlCount ?? '');
  await page.locator('.dw-progress').waitFor({ state: 'hidden', timeout: 10000 });
  await page.waitForFunction(() => (window.__dewarpCalls ?? []).filter((c) => c[1] === 'precise').length === 3, null, { timeout: 10000 });
  check('download success flattens all pages with precise',
    await page.locator('.scanrv-switch-box').isChecked()
    && (await page.evaluate(() => localStorage.getItem('dw.scanDewarp'))) === '1');
  // 스위치를 껐다 켜면: 이미 해 본 쪽은 다시 펴지 않는다(캐시)
  await page.click('.scanrv-switch');
  await page.waitForFunction(() => !document.querySelector('.scanrv-switch-box:checked'), null, { timeout: 5000 });
  await page.click('.scanrv-switch');
  await page.waitForSelector('.scanrv-switch-box:checked');
  await sleep(400);
  check('cached re-enable does not re-run dewarp', (await page.evaluate(() => (window.__dewarpCalls ?? []).filter((c) => c[1] === 'precise').length)) === 3);
  // 쪽 판정: 편 쪽의 글자가 줄면 원본 쪽·원본 글줄을 쓴다
  await page.evaluate(() => {
    const few = [{ text: '가나', x: 0.08, y: 0.06, w: 0.2, h: 0.045 }];
    window.__ocrMap = {
      '/tmp/dw-scan-1.flat.jpg': few, '/tmp/dw-scan-2.flat.jpg': few, '/tmp/dw-scan-3.flat.jpg': few,
    };
    window.__ocrCalls = [];
  });
  await page.click('.scanrv-make');
  await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
  await sleep(2500);
  const pdflib = await import('pdf-lib');
  const jpegXo = async (doc) => {
    const out = [];
    for (const p of doc.getPages()) {
      const xo = p.node.Resources().lookup(pdflib.PDFName.of('XObject'), pdflib.PDFDict);
      out.push(Buffer.from(doc.context.lookup(xo.entries()[0][1]).contents));
    }
    return out;
  };
  const pagePx = (jpegs) => page.evaluate(async (b64s) => {
    const out = [];
    for (const b64 of b64s) {
      const bmp = await createImageBitmap(await (await fetch('data:image/jpeg;base64,' + b64)).blob());
      const c = document.createElement('canvas'); c.width = bmp.width; c.height = bmp.height;
      const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
      out.push(Array.from(g.getImageData(Math.round(bmp.width * 0.12), Math.round(bmp.height * 0.12), 1, 1).data.slice(0, 3)));
    }
    return out;
  }, jpegs.map((b) => b.toString('base64')));
  // 이 블록은 PDF를 두 번 만들므로 첫 문서를 읽는 savedBytes 대신 목 invoke로 마지막 문서를 읽는다
  const lastDocBytes = async () => Buffer.from(await page.evaluate(async () => {
    const docs = await window.__TAURI_INTERNALS__.invoke('list_docs');
    const buf = await window.__TAURI_INTERNALS__.invoke('read_doc', { id: docs[docs.length - 1].id });
    let s = '';
    for (const b of new Uint8Array(buf)) s += String.fromCharCode(b);
    return btoa(s);
  }), 'base64');
  // 어두운 판(정밀)인지 밝은 원본인지: 제일 밝은 채널로 가린다(원본 ≥160, 정밀 ≤120, JPEG 오차 여유)
  const kinds = (px) => px.map((rgb) => {
    const dom = Math.max(...rgb);
    return dom > 160 ? 'orig' : dom < 120 ? 'flat' : `?${rgb.join(',')}`;
  });
  const bytes1 = await lastDocBytes();
  writeFileSync(path.join(outDir, 'scanp-fallback.pdf'), bytes1);
  const d1 = await pdflib.PDFDocument.load(bytes1);
  check('judge keeps all kept pages', d1.getPageCount() === 3, String(d1.getPageCount()));
  const px1 = await pagePx(await jpegXo(d1));
  check('pages whose OCR lost text fall back to originals', JSON.stringify(kinds(px1)) === '["orig","orig","orig"]', JSON.stringify(kinds(px1)));
  const calls1 = await page.evaluate(() => window.__ocrCalls);
  check('judge reads both the flat and the original page',
    calls1.filter((p) => p.endsWith('.flat.jpg')).length === 3 && calls1.filter((p) => !p.endsWith('.flat.jpg')).length === 3, JSON.stringify(calls1));
  const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
  const doc1 = await pdfjs.getDocument({ data: new Uint8Array(bytes1), useSystemFonts: true }).promise;
  const t1 = (await (await doc1.getPage(1)).getTextContent()).items.map((i) => i.str).join('');
  check('fallback pages carry the original OCR lines', t1.includes('가나다 스캔 글줄'), t1.slice(0, 40));
  // 두 번째 스캔: 켜짐 기억 + 파일 있음 → 묻지 않고 켜진 채로, 정밀로 편다. 이번엔 글자가 살아 있으니 편 쪽을 쓴다
  await page.click('#btn-back');
  await sleep(400);
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  await page.waitForSelector('.scanrv-switch-box:checked');
  check('second scan reopens switched on without the sheet',
    await page.locator('.scanrv-switch-box').isChecked() && await page.locator('.scanrv-dl').isHidden());
  await page.waitForFunction(() => (window.__dewarpCalls ?? []).filter((c) => c[1] === 'precise').length === 6, null, { timeout: 10000 }); // 새 스캔이므로 새로 편다
  await page.evaluate(() => { window.__ocrMap = {}; window.__ocrCalls = []; });
  await page.click('.scanrv-make');
  await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
  await sleep(2500);
  const bytes2 = await lastDocBytes();
  writeFileSync(path.join(outDir, 'scanp-precise.pdf'), bytes2);
  const d2 = await pdflib.PDFDocument.load(bytes2);
  const px2 = await pagePx(await jpegXo(d2));
  check('with intact OCR the precise pages are used', JSON.stringify(kinds(px2)) === '["flat","flat","flat"]', JSON.stringify(kinds(px2)));
  const doc2 = await pdfjs.getDocument({ data: new Uint8Array(bytes2), useSystemFonts: true }).promise;
  const t2 = (await (await doc2.getPage(1)).getTextContent()).items.map((i) => i.str).join('');
  check('kept flat pages carry their OCR lines', t2.includes('가나다 스캔 글줄'), t2.slice(0, 40));
  // 설정: 파일이 있을 때만 "정밀 펴기 파일 지우기" 행(설정은 홈 화면에 있다)
  await page.click('#btn-back');
  await sleep(400);
  await page.waitForSelector('#home:not([hidden])', { timeout: 15000 });
  await page.click('#btn-settings');
  await page.waitForSelector('[data-act="precise-del"]');
  check('settings row appears while the file is installed', await page.locator('[data-act="precise-del"]').isVisible());
  const rowText = (await page.textContent('[data-act="precise-del"]')) ?? '';
  check('settings row names the file and size', rowText.includes('정밀 펴기 파일 지우기') && rowText.includes('32MB'), rowText.trim());
  await shot(page, 'scanp-5-settings-row');
  await page.click('[data-act="precise-del"]');
  await page.waitForFunction(() => (document.querySelector('#sheet h2')?.textContent ?? '').includes('지울까요'), null, { timeout: 5000 });
  check('confirm sheet asks before deleting',
    ((await page.textContent('#sheet h2')) ?? '').includes('다시 쓰려면 다시 받아야 해요.'));
  await page.click('#sheet [data-act="del"]');
  await page.waitForFunction(() => !document.getElementById('toast')?.hidden && (document.getElementById('toast')?.textContent ?? '').includes('지웠어요'), null, { timeout: 5000 });
  await page.waitForFunction(() => (document.querySelector('#sheet h2')?.textContent ?? '') === '설정', null, { timeout: 5000 });
  await page.waitForFunction(() => !document.querySelector('[data-act="precise-del"]'), null, { timeout: 5000 });
  check('settings row hides after deleting', (await page.locator('[data-act="precise-del"]').count()) === 0);
  await shot(page, 'scanp-6-settings-after-delete');
  // 지운 뒤 스캔: 켜짐이 기억돼 있어도 파일이 없으면 끈 채로 열린다(시트는 자동으로 뜨지 않는다)
  await page.evaluate(() => document.getElementById('scrim').click());
  await sleep(300);
  await page.evaluate(() => { window.__preciseDownloadOk = false; });
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  await page.waitForFunction(() => !document.querySelector('.scanrv-switch-box')?.checked, null, { timeout: 5000 });
  check('remembered-on with a deleted file opens switched off without the sheet',
    !(await page.locator('.scanrv-switch-box').isChecked()) && await page.locator('.scanrv-dl').isHidden()
    && (await page.evaluate(() => localStorage.getItem('dw.scanDewarp'))) === '0');
  // 스위치를 켜면 시트가 뜨고, [받기]가 실패하면 토스트와 함께 스위치가 꺼진다
  await page.click('.scanrv-switch');
  await page.waitForSelector('.scanrv-switch-box:checked');
  await page.waitForSelector('.scanrv-dl:not([hidden])');
  await page.click('.scanrv-dl [data-act="get"]');
  await page.waitForFunction(() => !document.getElementById('toast')?.hidden && (document.getElementById('toast')?.textContent ?? '').includes('받지 못했어요'), null, { timeout: 8000 });
  await page.waitForFunction(() => !document.querySelector('.scanrv-switch-box')?.checked, null, { timeout: 5000 });
  check('failed download toasts and turns the switch back off', (await page.evaluate(() => localStorage.getItem('dw.scanDewarp'))) === '0');
  await page.click('.scanrv-cancel');
  await page.waitForSelector('.scanrv-sheet:not([hidden])');
  await page.click('[data-act="discard"]');
  await page.waitForSelector('#home:not([hidden])', { timeout: 15000 });
  await ctx.close();
}

// ── 자체 촬영: 가짜 카메라 다리(window.__dwCameraFake)로 자동 촬영·같은 쪽 두 번 금지·수동·버림 묻기·[완료]→정리 화면 ──
// 프레임은 시험이 window.__camEmit(frame)으로 직접 밀어 넣는다(네이티브가 분석 프레임을 주는 자리). 임의 접근 대기는
// 단언 대상 그 자체를 기다리는 waitForFunction으로 한다.
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true });
  await page.evaluate(() => {
    const mk = (css, label) => {
      const c = document.createElement('canvas'); c.width = 600; c.height = 800;
      const g = c.getContext('2d');
      g.fillStyle = css; g.fillRect(0, 0, 600, 800);
      g.fillStyle = '#ffffff'; g.font = '700 220px sans-serif'; g.textAlign = 'center'; g.textBaseline = 'middle';
      g.fillText(label, 300, 400);
      return c.toDataURL('image/jpeg', 0.9).split(',')[1];
    };
    // 잘라 둔 쪽(.crop.jpg)은 원본과 다른 어두운 판 — PDF 순서 확인은 이 색으로 한다.
    window.__scanJpegs = {
      '/tmp/dw-cap-1.jpg': mk('#cc3333', '1'), '/tmp/dw-cap-1.crop.jpg': mk('#aa2222', 'a'),
      '/tmp/dw-cap-2.jpg': mk('#33aa44', '2'), '/tmp/dw-cap-2.crop.jpg': mk('#22aa33', 'b'),
    };
    window.__ocrCalls = [];
    window.__dwScanNative = {
      ocrPage: async (p) => { window.__ocrCalls.push(p); return [{ text: '가나다 촬영 글줄', x: 0.08, y: 0.06, w: 0.6, h: 0.045 }]; },
      dewarpPage: async (p, mode, framed) => { window.__dewarpCapCalls = window.__dewarpCapCalls ?? []; window.__dewarpCapCalls.push([p, mode, framed ?? 'default']); return null; },
      // 정밀 펴기 파일이 깔린 것으로 둔다: 스위치를 켰을 때 받기 시트가 아니라 곧바로 펴기가 돌게(계약 단언용).
      preciseModelStatus: async () => ({ installed: true, bytes: 32 * 1024 * 1024 }),
      preciseModelDownload: async () => false,
      preciseModelDelete: async () => {},
    };
    // 가짜 카메라(계약은 src/scan-camera.ts의 CamSession). 찍힘 기록은 __camCalls, 프레임 주입은 __camEmit.
    window.__camCalls = { open: [], shoot: [], torch: [], close: 0 };
    window.__camQuad = null;
    let emit = null;
    window.__dwCameraFake = {
      open: async ({ book }) => { window.__camCalls.open.push(book); return { ok: true }; },
      frames: async (cb) => { emit = cb; return () => { emit = null; }; },
      shoot: async () => {
        const n = window.__camCalls.shoot.push(window.__camQuad);
        return { path: `/tmp/dw-cap-${n}.jpg`, w: 600, h: 800, quad: window.__camQuad };
      },
      torch: (on) => { window.__camCalls.torch.push(on); },
      close: () => { window.__camCalls.close += 1; },
    };
    window.__camEmit = (f) => emit?.(f);
  });
  const emit = (f) => page.evaluate((fr) => window.__camEmit(fr), f);
  const shoots = () => page.evaluate(() => window.__camCalls.shoot.length);
  const hint = () => page.evaluate(() => document.querySelector('.cap-hint')?.textContent ?? '');
  const Q = [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
  const stable = { quad: Q, motion: 0, sharp: 0.9 };
  const noQuad = { quad: null, motion: 0, sharp: 0 };
  const shaky = { quad: Q, motion: 0.4, sharp: 0.9 };

  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#capture-screen', { timeout: 15000 });
  // 시험에만 루트 바탕을 깔아 윤곽·안내가 스크린샷에 보이게 한다(기기에서는 네이티브 미리보기).
  // .cap-view에 깔면 뒤에 그려진 윤곽 SVG를 가리므로 루트에 깐다
  await page.evaluate(() => { document.querySelector('#capture-screen').style.background = 'linear-gradient(160deg,#6b5a48 0%,#8a7660 45%,#4e4236 100%)'; });
  check('camera screen opens with a transparent page background', await page.evaluate(() => document.documentElement.classList.contains('camera-on')));
  check('open asks for the rear camera (book off)', JSON.stringify(await page.evaluate(() => window.__camCalls.open)) === '[false]');
  await emit(noQuad); await emit(noQuad);
  await sleep(150);
  check('no-quad guide line is shown', (await hint()) === '종이가 화면 안에 다 들어오게 해 주세요', await hint());
  await shot(page, 'capture-0-searching');
  for (let i = 0; i < 8; i++) { await emit(shaky); await sleep(110); }
  check('unstable guide line is shown while shaking', (await hint()) === '그대로 잠깐 멈춰 주세요', await hint());
  check('no shot while shaking', (await shoots()) === 0);
  // 안정 프레임을 밀어 넣으면 0.8초 + 세기 0.5초 뒤 딱 한 번 찍는다
  await page.evaluate(() => { window.__camQuad = [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8]; });
  let guard = 0;
  while ((await shoots()) === 0 && guard < 40) { await emit(stable); await sleep(110); guard += 1; }
  await page.waitForFunction(() => window.__camCalls.shoot.length === 1, null, { timeout: 8000 });
  check('stable frames trigger exactly one auto shot', (await shoots()) === 1, String(await shoots()));
  check('the shot is cropped in the background with its quad',
    (await page.evaluate(() => window.__cropCalls.length)) === 1 && Array.isArray(await page.evaluate(() => window.__cropCalls[0][1])),
    JSON.stringify(await page.evaluate(() => window.__cropCalls)));
  check('shot guide names the count', ((await hint()).includes('찍었어요') && (await hint()).includes('1')), await hint());
  check('done button counts 1', (await page.textContent('.cap-done-count')) === '1');
  await shot(page, 'capture-1-live');
  // 같은 자리를 계속 비춰도 다시 찍지 않는다(같은 쪽 두 번 금지)
  for (let i = 0; i < 12; i++) { await emit(stable); await sleep(110); }
  check('the same page does not shoot twice', (await shoots()) === 1, String(await shoots()));
  // 손전등 토글
  await page.click('#capture-screen [data-act="torch"]');
  await page.click('#capture-screen [data-act="torch"]');
  check('torch toggles on and off', JSON.stringify(await page.evaluate(() => window.__camCalls.torch)) === '[true,false]');
  // 자동 끔: 윤곽이 사라졌다 다시 나타나도 저절로 찍지 않는다(안내도 조용)
  await page.click('#capture-screen [data-act="auto"]');
  check('auto toggle remembers off in the store', (await page.evaluate(() => localStorage.getItem('dw.scanAuto'))) === '0');
  check('guide line goes quiet with auto off', (await hint()) === '');
  for (let i = 0; i < 6; i++) { await emit(noQuad); await sleep(110); }
  for (let i = 0; i < 18; i++) { await emit(stable); await sleep(110); }
  check('no auto shot while auto is off', (await shoots()) === 1, String(await shoots()));
  check('auto capsule shows off without error', await page.evaluate(() => document.querySelector('#capture-screen [data-act="auto"]').getAttribute('aria-pressed') === 'false'));
  await shot(page, 'capture-5-auto-off');
  // 수동 [찍기]: 바로 찍는다
  await page.click('.cap-shutter');
  await page.waitForFunction(() => window.__camCalls.shoot.length === 2, null, { timeout: 8000 });
  check('manual shutter shoots once more', (await shoots()) === 2);
  check('second shot crops again', (await page.evaluate(() => window.__cropCalls.length)) === 2);
  check('single mode does not ask scan_split', JSON.stringify(await page.evaluate(() => window.__splitCalls ?? [])) === '[]');
  check('shot guide updates the count', (await hint()).includes('2'), await hint());
  check('done button counts 2', (await page.textContent('.cap-done-count')) === '2');
  await shot(page, 'capture-2-shot');
  // [닫기]: 찍은 장이 있으면 한 번 묻고, [계속 찍기]는 화면에 남는다
  await page.click('#capture-screen [data-act="close"]');
  await page.waitForSelector('#capture-screen .scanrv-sheet:not([hidden])', { timeout: 5000 });
  check('close asks once with the count', ((await page.textContent('.scanrv-sheet-title')) ?? '').includes('2장을 버릴까요'));
  await shot(page, 'capture-3-ask');
  await page.click('#capture-screen [data-act="keep"]');
  await page.waitForFunction(() => document.querySelector('#capture-screen .scanrv-sheet')?.hidden === true, null, { timeout: 5000 });
  check('[계속 찍기] stays on the capture screen', await page.locator('#capture-screen').isVisible());
  // 책 두 쪽은 여기서 표식만 바꾼다
  await page.click('#capture-screen [data-act="mode-book"]');
  check('book mode flips the chooser only', await page.evaluate(() => document.querySelector('#capture-screen [data-act="mode-book"]').getAttribute('aria-pressed')) === 'true');
  // [완료] → 쪽 정리 화면: 카메라는 거둬지고, 잘라 둔 JPEG이 기본 쪽이다
  await page.click('#capture-screen [data-act="done"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  check('review screen opens with 2 pages', (await page.locator('.scanrv-cell').count()) === 2);
  check('capture screen is gone and the page is opaque again',
    (await page.locator('#capture-screen').count()) === 0 && !(await page.evaluate(() => document.documentElement.classList.contains('camera-on'))));
  check('camera session was closed', (await page.evaluate(() => window.__camCalls.close)) >= 1);
  // [PDF 만들기]: 펴기를 켜면 잘라 둔 두 쪽이 촬영 순서대로 PDF로
  await page.click('.scanrv-switch');
  await page.waitForSelector('.scanrv-switch-box:checked');
  await page.click('.scanrv-make');
  await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
  await sleep(2500);
  check('OCR ran on the cropped pages, once each',
    JSON.stringify(await page.evaluate(() => window.__ocrCalls)) === JSON.stringify(['/tmp/dw-cap-1.crop.jpg', '/tmp/dw-cap-2.crop.jpg']),
    JSON.stringify(await page.evaluate(() => window.__ocrCalls)));
  // 정밀 펴기는 모서리를 자동으로 잡은 쪽의 원본 사진을 framed=false로 편다.
  // 자른 쪽을 framed 기본값으로 펴면 자른 쪽에 남은 배경을 쪽 안으로 끌어 들인다.
  // 기본값은 'default'로 적어 framed=false와 구분한다.
  check('camera pages dewarp the original photo without frame guidance',
    JSON.stringify(await page.evaluate(() => window.__dewarpCapCalls ?? [])) === JSON.stringify([['/tmp/dw-cap-1.jpg', 'precise', false], ['/tmp/dw-cap-2.jpg', 'precise', false]]),
    JSON.stringify(await page.evaluate(() => window.__dewarpCapCalls)));
  const bytes = await savedBytes(page);
  writeFileSync(path.join(outDir, 'capture-saved.pdf'), bytes);
  const pdflib = await import('pdf-lib');
  const d = await pdflib.PDFDocument.load(bytes);
  check('capture PDF has 2 pages', d.getPageCount() === 2, String(d.getPageCount()));
  const jpegs = [];
  for (const p of d.getPages()) {
    const xo = p.node.Resources().lookup(pdflib.PDFName.of('XObject'), pdflib.PDFDict);
    jpegs.push(Buffer.from(d.context.lookup(xo.entries()[0][1]).contents));
  }
  const px = await page.evaluate(async (b64s) => {
    const out = [];
    for (const b64 of b64s) {
      const bmp = await createImageBitmap(await (await fetch('data:image/jpeg;base64,' + b64)).blob());
      const c = document.createElement('canvas'); c.width = bmp.width; c.height = bmp.height;
      const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
      out.push(Array.from(g.getImageData(Math.round(bmp.width * 0.12), Math.round(bmp.height * 0.12), 1, 1).data.slice(0, 3)));
    }
    return out;
  }, jpegs.map((b) => b.toString('base64')));
  const dom = ([r, g, b]) => (r > g + 20 && r > b + 20 ? 'red' : g > r + 20 && g > b + 20 ? 'green' : `?${r},${g},${b}`);
  check('PDF pages keep the capture order (red then green)', px.length === 2 && dom(px[0]) === 'red' && dom(px[1]) === 'green', JSON.stringify(px.map(dom)));
  const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
  const doc = await pdfjs.getDocument({ data: new Uint8Array(bytes), useSystemFonts: true }).promise;
  const tc = (await (await doc.getPage(1)).getTextContent()).items.map((i) => i.str).join('');
  check('fake OCR line became invisible text on page 1', tc.includes('가나다 촬영 글줄'), tc.slice(0, 60));
  check('scan_clean ran after the capture flow', (await page.evaluate(() => window.__scanCleaned ?? 0)) >= 1);
  await ctx.close();
}

// ── 촬영 화면 반응형(cam-ui): 320px·큰 글자(--fs 1.3)에서도 띠 단추가 화면 안에 다 들어간다 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true, width: 320 });
  await page.evaluate(() => {
    const c = document.createElement('canvas'); c.width = 600; c.height = 800;
    const g = c.getContext('2d'); g.fillStyle = '#3366cc'; g.fillRect(0, 0, 600, 800);
    const b64 = c.toDataURL('image/jpeg', 0.9).split(',')[1];
    window.__scanJpegs = { '/tmp/dw-cap-1.jpg': b64 };
    window.__dwScanNative = {
      ocrPage: async () => [], dewarpPage: async () => null,
      preciseModelStatus: async () => ({ installed: true, bytes: 32 * 1024 * 1024 }),
      preciseModelDownload: async () => false, preciseModelDelete: async () => {},
    };
    window.__camCalls = { open: [], shoot: [], torch: [], close: 0 };
    window.__camQuad = null;
    let emit = null;
    window.__dwCameraFake = {
      open: async () => ({ ok: true }),
      frames: async (cb) => { emit = cb; return () => { emit = null; }; },
      shoot: async () => { window.__camCalls.shoot.push(window.__camQuad); return { path: '/tmp/dw-cap-1.jpg', w: 600, h: 800, quad: window.__camQuad }; },
      torch: () => {}, close: () => { window.__camCalls.close += 1; },
    };
    window.__camEmit = (f) => emit?.(f);
  });
  const fitVisible = () => page.evaluate(() => {
    const bad = [];
    let n = 0;
    for (const el of document.querySelectorAll('#capture-screen button')) {
      if (!el.getClientRects().length) continue;
      n += 1;
      const r = el.getBoundingClientRect();
      if (r.left < -0.5 || r.right > window.innerWidth + 0.5) bad.push(`offscreen ${el.dataset.act}@${Math.round(r.left)}-${Math.round(r.right)}`);
      // 셔터는 세기 고리(절대 위치, 손댐 없음)가 테두리 밖으로 일부러 나가므로 겉넓이 검사는 뺀다
      if (el.dataset.act !== 'shoot' && el.scrollWidth > el.clientWidth + 1) bad.push(`overflow ${el.dataset.act}`);
    }
    return { n, bad, scroll: document.documentElement.scrollWidth > window.innerWidth };
  });
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#capture-screen', { timeout: 15000 });
  // 시험에만 루트 바탕을 깔아 윤곽·안내가 스크린샷에 보이게 한다(기기에서는 네이티브 미리보기)
  await page.evaluate(() => { document.querySelector('#capture-screen').style.background = 'linear-gradient(160deg,#6b5a48 0%,#8a7660 45%,#4e4236 100%)'; });
  for (let i = 0; i < 4; i++) { await page.evaluate((fr) => window.__camEmit(fr), { quad: null, motion: 0, sharp: 0 }); await sleep(150); }
  const fit1 = await fitVisible();
  check('capture bands fit at 320px, --fs 1 (searching)', fit1.n === 7 && fit1.bad.length === 0 && !fit1.scroll, JSON.stringify(fit1));
  await shot(page, 'capture-6-searching-320');
  await page.evaluate(() => document.documentElement.style.setProperty('--fs', '1.3'));
  await sleep(300);
  const fit2 = await fitVisible();
  check('capture bands fit at 320px, --fs 1.3', fit2.n === 7 && fit2.bad.length === 0 && !fit2.scroll, JSON.stringify(fit2));
  await shot(page, 'capture-7-searching-320-fs13');
  await page.click('#capture-screen [data-act="torch"]');
  await page.click('#capture-screen [data-act="auto"]');
  await sleep(200);
  check('torch highlights when on', await page.evaluate(() => document.querySelector('#capture-screen [data-act="torch"]').getAttribute('aria-pressed')) === 'true');
  await shot(page, 'capture-8-auto-off-320-fs13');
  await ctx.close();
}

// ── 책 두 쪽: 책 모드로 찍으면 scan_split 목이 가른 왼쪽·오른쪽 두 쪽(왼쪽 먼저).
// 가르기가 실패하면(깨진 입력처럼 null) 찍은 그대로 한 쪽으로 들어간다 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true });
  await page.evaluate(() => {
    const mk = (css, label) => {
      const c = document.createElement('canvas'); c.width = 600; c.height = 800;
      const g = c.getContext('2d');
      g.fillStyle = css; g.fillRect(0, 0, 600, 800);
      g.fillStyle = '#ffffff'; g.font = '700 220px sans-serif'; g.textAlign = 'center'; g.textBaseline = 'middle';
      g.fillText(label, 300, 400);
      return c.toDataURL('image/jpeg', 0.9).split(',')[1];
    };
    // 반쪽은 잘라 둔 쪽처럼 다른 색 판 — 검토·PDF 순서 확인은 이 색으로 한다.
    window.__scanJpegs = {
      '/tmp/dw-cap-1.jpg': mk('#cc3333', 'S'),
      '/tmp/dw-cap-1-L.jpg': mk('#aa2222', 'L'),
      '/tmp/dw-cap-1-R.jpg': mk('#22aa33', 'R'),
      '/tmp/dw-cap-2.jpg': mk('#cc8833', 'F'),
    };
    window.__splitCalls = [];
    window.__splitFail = false;
    window.__ocrCalls = [];
    window.__dwScanNative = {
      ocrPage: async (p) => { window.__ocrCalls.push(p); return [{ text: '책 두 쪽 글줄', x: 0.08, y: 0.06, w: 0.6, h: 0.045 }]; },
      dewarpPage: async (p, mode, framed) => { window.__dewarpCapCalls = window.__dewarpCapCalls ?? []; window.__dewarpCapCalls.push([p, mode, framed ?? 'default']); return null; },
      preciseModelStatus: async () => ({ installed: true, bytes: 32 * 1024 * 1024 }),
      preciseModelDownload: async () => false,
      preciseModelDelete: async () => {},
    };
    window.__camCalls = { open: [], shoot: [], torch: [], close: 0 };
    window.__camQuad = null;
    let emit = null;
    window.__dwCameraFake = {
      open: async ({ book }) => { window.__camCalls.open.push(book); return { ok: true }; },
      frames: async (cb) => { emit = cb; return () => { emit = null; }; },
      shoot: async () => {
        const n = window.__camCalls.shoot.push(window.__camQuad);
        return { path: `/tmp/dw-cap-${n}.jpg`, w: 600, h: 800, quad: window.__camQuad };
      },
      torch: (on) => { window.__camCalls.torch.push(on); },
      close: () => { window.__camCalls.close += 1; },
    };
    window.__camEmit = (f) => emit?.(f);
  });
  const hint = () => page.evaluate(() => document.querySelector('.cap-hint')?.textContent ?? '');
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#capture-screen', { timeout: 15000 });
  await page.click('#capture-screen [data-act="mode-book"]');
  check('book mode flips the chooser', await page.evaluate(() => document.querySelector('#capture-screen [data-act="mode-book"]').getAttribute('aria-pressed')) === 'true');
  // 수동 찍기 한 장: scan_split → 왼쪽·오른쪽 두 쪽(각자 scan_crop으로 윤곽을 다시 찾는다)
  await page.click('.cap-shutter');
  await page.waitForFunction(() => (window.__cropCalls?.length ?? 0) === 2, null, { timeout: 8000 });
  check('book shot asks scan_split once with the photo path',
    JSON.stringify(await page.evaluate(() => window.__splitCalls)) === JSON.stringify(['/tmp/dw-cap-1.jpg']),
    JSON.stringify(await page.evaluate(() => window.__splitCalls)));
  check('both halves re-detect their own outline (no quad passed)',
    JSON.stringify(await page.evaluate(() => window.__cropCalls)) === JSON.stringify([['/tmp/dw-cap-1-L.jpg', null], ['/tmp/dw-cap-1-R.jpg', null]]),
    JSON.stringify(await page.evaluate(() => window.__cropCalls)));
  check('done counts the two pages', (await page.textContent('.cap-done-count')) === '2');
  check('shot guide counts pages, not shots', ((await hint()).includes('찍었어요') && (await hint()).includes('2')), await hint());
  await shot(page, 'capture-book-1-split');
  // [완료] → 정리 화면: 반쪽 두 쪽이 촬영 순서(왼쪽 먼저)로 들어간다
  await page.click('#capture-screen [data-act="done"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  check('review screen opens with the two halves', (await page.locator('.scanrv-cell').count()) === 2);
  await page.click('.scanrv-switch');
  await page.waitForSelector('.scanrv-switch-box:checked');
  await page.click('.scanrv-make');
  await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
  await sleep(2500);
  check('pages run OCR left first, right second',
    JSON.stringify(await page.evaluate(() => window.__ocrCalls)) === JSON.stringify(['/tmp/dw-cap-1-L.jpg', '/tmp/dw-cap-1-R.jpg']),
    JSON.stringify(await page.evaluate(() => window.__ocrCalls)));
  // 나눈 두 쪽도 같은 계약: 저마다의 반쪽 사진을 framed=false로 편다.
  check('halves dewarp their own photo without frame guidance',
    JSON.stringify(await page.evaluate(() => window.__dewarpCapCalls ?? [])) === JSON.stringify([['/tmp/dw-cap-1-L.jpg', 'precise', false], ['/tmp/dw-cap-1-R.jpg', 'precise', false]]),
    JSON.stringify(await page.evaluate(() => window.__dewarpCapCalls)));
  await ctx.close();
}

// ── 책 두 쪽 가르기 실패: scan_split이 null을 돌려주면 찍은 그대로 한 쪽 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true });
  await page.evaluate(() => {
    const c = document.createElement('canvas'); c.width = 600; c.height = 800;
    const g = c.getContext('2d');
    g.fillStyle = '#cc8833'; g.fillRect(0, 0, 600, 800);
    window.__scanJpegs = { '/tmp/dw-cap-1.jpg': c.toDataURL('image/jpeg', 0.9).split(',')[1] };
    window.__splitFail = true;
    window.__dwScanNative = {
      ocrPage: async () => [], dewarpPage: async () => null,
      preciseModelStatus: async () => ({ installed: false, bytes: 0 }), preciseModelDownload: async () => false, preciseModelDelete: async () => {},
    };
    window.__camCalls = { open: [], shoot: [], torch: [], close: 0 };
    window.__camQuad = null;
    let emit = null;
    window.__dwCameraFake = {
      open: async () => ({ ok: true }),
      frames: async (cb) => { emit = cb; return () => { emit = null; }; },
      shoot: async () => {
        const n = window.__camCalls.shoot.push(window.__camQuad);
        return { path: `/tmp/dw-cap-${n}.jpg`, w: 600, h: 800, quad: window.__camQuad };
      },
      torch: () => {},
      close: () => { window.__camCalls.close += 1; },
    };
    window.__camEmit = (f) => emit?.(f);
  });
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#capture-screen', { timeout: 15000 });
  await page.click('#capture-screen [data-act="mode-book"]');
  await page.click('.cap-shutter');
  await page.waitForFunction(() => window.__camCalls.shoot.length === 1, null, { timeout: 8000 });
  await page.waitForFunction(() => (window.__cropCalls?.length ?? 0) === 1, null, { timeout: 8000 });
  check('failed split keeps the shot as one page', (await page.textContent('.cap-done-count')) === '1');
  check('the kept shot still re-detects its outline (no quad passed)',
    JSON.stringify(await page.evaluate(() => window.__cropCalls)) === JSON.stringify([['/tmp/dw-cap-1.jpg', null]]),
    JSON.stringify(await page.evaluate(() => window.__cropCalls)));
  await shot(page, 'capture-book-2-kept');
  await page.click('#capture-screen [data-act="done"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  check('review screen opens with the single kept shot', (await page.locator('.scanrv-cell').count()) === 1);
  await page.click('.scanrv-cancel');
  await page.waitForSelector('#scan-review .scanrv-sheet:not([hidden])');
  await page.click('#scan-review [data-act="discard"]');
  await page.waitForSelector('#home:not([hidden])', { timeout: 15000 });
  await ctx.close();
}

// ── 자체 촬영 대체·권한: 가짜 카메라가 unavailable이면 OS 스캐너로, denied면 권한 화면 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true });
  await page.evaluate(() => {
    const c = document.createElement('canvas'); c.width = 600; c.height = 800;
    const g = c.getContext('2d'); g.fillStyle = '#3366cc'; g.fillRect(0, 0, 600, 800);
    const b64 = c.toDataURL('image/jpeg', 0.9).split(',')[1];
    window.__scanJpegs = { '/tmp/dw-scan-1.jpg': b64, '/tmp/dw-scan-2.jpg': b64, '/tmp/dw-scan-3.jpg': b64 };
    window.__dwScanNative = {
      ocrPage: async () => [], dewarpPage: async () => null,
      preciseModelStatus: async () => ({ installed: false, bytes: 0 }), preciseModelDownload: async () => false, preciseModelDelete: async () => {},
    };
    window.__camCalls = { open: [], shoot: [], torch: [], close: 0 };
    let emit = null;
    window.__dwCameraFake = {
      open: async () => ({ ok: false, reason: 'unavailable' }),
      frames: async (cb) => { emit = cb; return () => { emit = null; }; },
      shoot: async () => { throw new Error('no camera'); },
      torch: () => {},
      close: () => { window.__camCalls.close += 1; },
    };
    window.__camEmit = (f) => emit?.(f);
  });
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  check('unavailable camera falls back to the OS scanner', (await page.locator('.scanrv-cell').count()) === 3);
  check('OS-scanner pages show no corners button (no original photo to fix)', (await page.locator('.scanrv-ops [data-act="corners"]').count()) === 0);
  check('no capture screen and no transparent background',
    (await page.locator('#capture-screen').count()) === 0 && !(await page.evaluate(() => document.documentElement.classList.contains('camera-on'))));
  // [취소]: 쪽이 있으면 한 번 묻고 [버리기]로 스캔을 버린다
  await page.click('.scanrv-cancel');
  await page.waitForSelector('#scan-review .scanrv-sheet:not([hidden])');
  await page.click('#scan-review [data-act="discard"]');
  await page.waitForSelector('#home:not([hidden])', { timeout: 15000 });
  // denied: 권한 화면 → [설정 열기]는 명령을 세고, [닫기]는 조용히 끝낸다
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.evaluate(() => { window.__dwCameraFake.open = async () => ({ ok: false, reason: 'denied' }); });
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#capture-screen .cap-denied', { timeout: 15000 });
  check('denied opens the permission screen', ((await page.textContent('.cap-denied-msg')) ?? '').includes('권한을 켜 주세요'));
  await shot(page, 'capture-4-denied');
  check('permission screen keeps the page opaque', !(await page.evaluate(() => document.documentElement.classList.contains('camera-on'))));
  await page.click('.cap-denied [data-act="settings"]');
  await sleep(300);
  check('[설정 열기] asks the native side to open settings', (await page.evaluate(() => window.__appSettingsOpened ?? 0)) >= 1);
  await page.click('.cap-denied [data-act="close"]');
  await page.waitForSelector('#home:not([hidden])', { timeout: 15000 });
  check('[닫기] on the permission screen ends the flow quietly', (await page.locator('#capture-screen').count()) === 0);
  await ctx.close();
}

// ── 모서리 고치기: 자체 촬영 쪽의 [모서리 고치기] → 편집기에서 꼭짓점 끌기·적용 → 다시 자른 쪽으로 갈아낌.
// 끌기는 가짜 포인터 이벤트(dispatchEvent)로 보낸다 — 실제 손가락 경로와 같은 창 이벤트를 쓴다. ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true });
  await page.evaluate(() => {
    const mk = (css, label) => {
      const c = document.createElement('canvas'); c.width = 600; c.height = 800;
      const g = c.getContext('2d');
      g.fillStyle = css; g.fillRect(0, 0, 600, 800);
      g.fillStyle = '#ffffff'; g.font = '700 220px sans-serif'; g.textAlign = 'center'; g.textBaseline = 'middle';
      g.fillText(label, 300, 400);
      return c.toDataURL('image/jpeg', 0.9).split(',')[1];
    };
    // 썸네일 처음(red a) → 모서리 적용 뒤(blue F): 색으로 다시 잘린 쪽을 판별한다
    window.__scanJpegs = {
      '/tmp/dw-cap-1.jpg': mk('#cc3333', '1'), '/tmp/dw-cap-1.crop.jpg': mk('#aa2222', 'a'),
      '/tmp/dw-cap-2.jpg': mk('#33aa44', '2'), '/tmp/dw-cap-2.crop.jpg': mk('#22aa33', 'b'),
      '/tmp/dw-cap-1.crop2.jpg': mk('#1144aa', 'F'),
    };
    window.__ocrCalls = [];
    window.__dwScanNative = {
      ocrPage: async (p) => { window.__ocrCalls.push(p); return [{ text: '가나다 촬영 글줄', x: 0.08, y: 0.06, w: 0.6, h: 0.045 }]; },
      dewarpPage: async (p, mode, framed) => { window.__dewarpFixCalls = window.__dewarpFixCalls ?? []; window.__dewarpFixCalls.push([p, mode, framed ?? 'default']); return null; },
      preciseModelStatus: async () => ({ installed: true, bytes: 32 * 1024 * 1024 }),
      preciseModelDownload: async () => false,
      preciseModelDelete: async () => {},
    };
    window.__camCalls = { open: [], shoot: [], torch: [], close: 0 };
    window.__camQuad = null;
    let emit = null;
    window.__dwCameraFake = {
      open: async ({ book }) => { window.__camCalls.open.push(book); return { ok: true }; },
      frames: async (cb) => { emit = cb; return () => { emit = null; }; },
      shoot: async () => {
        const n = window.__camCalls.shoot.push(window.__camQuad);
        return { path: `/tmp/dw-cap-${n}.jpg`, w: 600, h: 800, quad: window.__camQuad };
      },
      torch: (on) => { window.__camCalls.torch.push(on); },
      close: () => { window.__camCalls.close += 1; },
    };
    window.__camEmit = (f) => emit?.(f);
    // 편집기가 처음 열 때·[다시 찾기] 때 돌아오는 탐지 결과(잘 찾은 것으로 둔다)
    window.__detectQuad = [0.12, 0.1, 0.88, 0.14, 0.86, 0.86, 0.14, 0.9];
    window.__detectCalls = 0;
  });
  const emit = (f) => page.evaluate((fr) => window.__camEmit(fr), f);
  const Q = [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
  const stable = { quad: Q, motion: 0, sharp: 0.9 };
  const capNs = () => page.$$eval('.scanrv-cell', (els) => els.map((e) => e.dataset.n));
  const tl = () => page.evaluate(() => { // 윤곽 선 첫 점(왼위)을 사진 비율 좌표로
    const s = document.querySelector('.cnr-stage').getBoundingClientRect();
    const f = document.querySelector('.cnr-quad-line').getAttribute('points').split(' ')[0].split(',');
    return { x: +f[0] / s.width, y: +f[1] / s.height };
  });
  const winMove = (fx, fy) => page.evaluate(([fx2, fy2]) => {
    const s = document.querySelector('.cnr-stage').getBoundingClientRect();
    window.dispatchEvent(new PointerEvent('pointermove', { clientX: s.left + s.width * fx2, clientY: s.top + s.height * fy2, pointerId: 1, bubbles: true }));
  }, [fx, fy]);

  // 두 장을 찍어 쪽 정리 화면까지(자동 1장 + 수동 1장)
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#capture-screen', { timeout: 15000 });
  // 촬영 결과가 줄 quad: 없으면 배경 자르기가 생략되어 쪽이 사진 경로가 된다(꼭 자르게 준비한다)
  await page.evaluate(() => { window.__camQuad = [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8]; });
  let guard = 0;
  while ((await page.evaluate(() => window.__camCalls.shoot.length)) === 0 && guard < 40) { await emit(stable); await sleep(110); guard += 1; }
  await page.waitForFunction(() => window.__camCalls.shoot.length === 1, null, { timeout: 8000 });
  await page.click('.cap-shutter');
  await page.waitForFunction(() => window.__camCalls.shoot.length === 2, null, { timeout: 8000 });
  await page.click('#capture-screen [data-act="done"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  check('camera pages show the corners button, two of them', (await page.locator('.scanrv-ops [data-act="corners"]').count()) === 2);
  check('corners button names the position for screen readers',
    (await page.getAttribute('.scanrv-cell[data-n="1"] [data-act="corners"]', 'aria-label')) === '1쪽 모서리 고치기');
  const cb = await page.locator('.scanrv-cell[data-n="1"] [data-act="corners"]').boundingBox();
  check('corners button is 44px tall with an icon and a label like the other ops buttons',
    cb.height >= 44 && (await page.locator('.scanrv-cell[data-n="1"] [data-act="corners"] svg').count()) === 1
    && ((await page.textContent('.scanrv-cell[data-n="1"] [data-act="corners"] span')) ?? '') === '모서리 고치기', JSON.stringify(cb));
  const thumbBefore = await page.getAttribute('.scanrv-cell[data-n="1"] .scanrv-thumb', 'src');

  // 편집기: 처음 열면 탐지 사각형부터
  await page.locator('.scanrv-cell[data-n="1"] [data-act="corners"]').click();
  await page.waitForSelector('#corners-editor', { timeout: 5000 });
  await page.waitForFunction(() => (document.querySelector('#corners-editor .cnr-quad-line')?.getAttribute('points') ?? '').length > 0, null, { timeout: 5000 });
  check('editor opens fitted to the photo and starts from the detected quad',
    (await page.evaluate(() => document.querySelector('#corners-editor .cnr-photo')?.naturalWidth)) === 600
    && await page.evaluate(() => {
      const s = document.querySelector('.cnr-stage').getBoundingClientRect();
      const f = document.querySelector('.cnr-quad-line').getAttribute('points').split(' ')[0].split(',');
      return Math.abs(+f[0] / s.width - 0.12) < 0.005 && Math.abs(+f[1] / s.height - 0.1) < 0.005;
    }));
  check('corner handles carry screen-reader labels',
    (await page.getAttribute('#corners-editor .cnr-h[data-i="0"]', 'aria-label')) === '왼쪽 위 모서리'
    && (await page.getAttribute('#corners-editor .cnr-h[data-i="2"]', 'aria-label')) === '오른쪽 아래 모서리');
  check('editor buttons and handles are 44px or taller', await page.evaluate(() =>
    [...document.querySelectorAll('#corners-editor .cnr-btn, #corners-editor .cnr-apply, #corners-editor .cnr-h')]
      .every((b) => b.getBoundingClientRect().height >= 44)));
  check('opening the editor ran detect once', (await page.evaluate(() => window.__detectCalls)) === 1);
  await shot(page, 'corners-1-editor');

  // 꼭짓점 0(왼위) 끌기: (0.07, 0.12)로 → 확대경이 뜬다. 오목해지는 자리(0.95, 0.3)는 거부된다
  const hd = await page.locator('#corners-editor .cnr-h[data-i="0"]').boundingBox();
  await page.evaluate(([x, y]) => document.querySelector('#corners-editor .cnr-h[data-i="0"]')
    .dispatchEvent(new PointerEvent('pointerdown', { clientX: x, clientY: y, pointerId: 1, bubbles: true })), [hd.x + hd.width / 2, hd.y + hd.height / 2]);
  await winMove(0.07, 0.12);
  await sleep(100);
  check('loupe shows while dragging', await page.locator('#corners-editor .cnr-loupe').isVisible());
  await shot(page, 'corners-2-loupe');
  await winMove(0.95, 0.3); // 왼위를 오른위 너머로 감기(오목)
  await sleep(80);
  const rejectedPt = await tl();
  check('concave placement is rejected, last convex spot kept',
    Math.abs(rejectedPt.x - 0.07) < 0.005 && Math.abs(rejectedPt.y - 0.12) < 0.005, JSON.stringify(rejectedPt));
  await winMove(0.07, 0.12);
  await page.evaluate(() => window.dispatchEvent(new PointerEvent('pointerup', { pointerId: 1, bubbles: true })));
  await sleep(80);
  check('loupe hides when the drag ends', await page.locator('#corners-editor .cnr-loupe').isHidden());
  const dragged = await tl();
  check('drag moved the corner to (0.07, 0.12)', Math.abs(dragged.x - 0.07) < 0.005 && Math.abs(dragged.y - 0.12) < 0.005, JSON.stringify(dragged));
  await page.locator('#corners-editor .cnr-h[data-i="0"]').press('ArrowLeft');
  const keyed = await tl();
  check('arrow key moves the focused corner by 1%', Math.abs(keyed.x - (dragged.x - 0.01)) < 0.003 && Math.abs(keyed.y - dragged.y) < 0.003, JSON.stringify(keyed));

  // [적용]: 옮긴 사각형으로 다시 자르고, 쪽이 갈아낌된다
  await page.click('#corners-editor .cnr-apply');
  await page.waitForFunction(() => document.getElementById('corners-editor') === null, null, { timeout: 15000 });
  const crops = await page.evaluate(() => window.__cropCalls);
  const wantQuad = [0.06, 0.12, 0.88, 0.14, 0.86, 0.86, 0.14, 0.9]; // 0.07 - 0.01은 부동소수 오차가 있으므로 여유로 비교한다
  check('[적용] crops the photo with the moved quad',
    crops.length === 3 && crops[2][0] === '/tmp/dw-cap-1.jpg' && Array.isArray(crops[2][1]) && crops[2][1].length === 8
    && wantQuad.every((v, i) => Math.abs(crops[2][1][i] - v) < 1e-6), JSON.stringify(crops[2]));
  await page.waitForFunction((old) => document.querySelector('.scanrv-cell[data-n="1"] .scanrv-thumb')?.getAttribute('src') !== old, thumbBefore, { timeout: 5000 });
  const pxThumb = await page.evaluate(async () => {
    const src = document.querySelector('.scanrv-cell[data-n="1"] .scanrv-thumb').getAttribute('src');
    const bmp = await createImageBitmap(await (await fetch(src)).blob());
    const c = document.createElement('canvas'); c.width = bmp.width; c.height = bmp.height;
    const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
    return Array.from(g.getImageData(Math.round(bmp.width * 0.12), Math.round(bmp.height * 0.12), 1, 1).data.slice(0, 3)); // 가운데는 흰 글자라 모서리 쪽 색으로
  });
  check('page 1 thumbnail now shows the re-cropped blue page', pxThumb[2] > pxThumb[0] + 20 && pxThumb[2] > pxThumb[1] + 20, JSON.stringify(pxThumb));
  check('the fixed page keeps its position', JSON.stringify(await capNs()) === '["1","2"]', JSON.stringify(await capNs()));

  // 펴기를 켜면: 모서리를 고친 쪽(쪽에 맞게 자른 쪽)은 다시 자른 쪽을 framed 기본값으로, 다른 쪽은 원본 사진을
  // framed=false로 편다.
  await page.click('.scanrv-switch');
  await page.waitForFunction(() => (window.__dewarpFixCalls ?? []).length === 2, null, { timeout: 15000 });
  check('flatten: fixed page dewarps the recrop path framed, other page the photo unframed',
    JSON.stringify(await page.evaluate(() => window.__dewarpFixCalls))
      === JSON.stringify([['/tmp/dw-cap-1.crop2.jpg', 'precise', 'default'], ['/tmp/dw-cap-2.jpg', 'precise', false]]),
    JSON.stringify(await page.evaluate(() => window.__dewarpFixCalls)));

  // 다시 열면 마지막 사각형부터(탐지를 다시 하지 않는다), [다시 찾기]는 탐지를 돌린다
  await page.locator('.scanrv-cell[data-n="1"] [data-act="corners"]').click();
  await page.waitForFunction(() => (document.querySelector('#corners-editor .cnr-quad-line')?.getAttribute('points') ?? '').length > 0, null, { timeout: 5000 });
  const reopened = await tl();
  check('reopening starts from the last applied quad without re-detecting',
    Math.abs(reopened.x - 0.06) < 0.005 && Math.abs(reopened.y - 0.12) < 0.005 && (await page.evaluate(() => window.__detectCalls)) === 1, JSON.stringify(reopened));
  await page.click('#corners-editor .cnr-bar [data-act="find"]');
  await page.waitForFunction(() => window.__detectCalls === 2, null, { timeout: 5000 });
  await sleep(100);
  const found = await tl();
  check('[다시 찾기] snaps to the detected quad', Math.abs(found.x - 0.12) < 0.005 && Math.abs(found.y - 0.1) < 0.005, JSON.stringify(found));

  // [취소]: 아무것도 바뀌지 않는다
  await page.click('#corners-editor .cnr-bar [data-act="cancel"]');
  await page.waitForFunction(() => document.getElementById('corners-editor') === null, null, { timeout: 5000 });
  const thumbAfterCancel = await page.getAttribute('.scanrv-cell[data-n="1"] .scanrv-thumb', 'src');
  check('[취소] crops nothing and keeps the applied thumbnail',
    (await page.evaluate(() => window.__cropCalls.length)) === 3 && thumbAfterCancel !== thumbBefore);

  // 하드웨어 뒤로와 같은 Escape도 조용히 닫는다
  await page.locator('.scanrv-cell[data-n="1"] [data-act="corners"]').click();
  await page.waitForFunction(() => (document.querySelector('#corners-editor .cnr-quad-line')?.getAttribute('points') ?? '').length > 0, null, { timeout: 5000 });
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.getElementById('corners-editor') === null, null, { timeout: 5000 });
  check('Escape closes the editor without cropping',
    (await page.evaluate(() => window.__cropCalls.length)) === 3 && (await page.evaluate(() => window.__detectCalls)) === 2);

  // [PDF 만들기]: 고친 쪽은 다시 자른 JPEG(파란 판), 다른 쪽은 잘라 둔 JPEG(초록 판)
  await page.click('.scanrv-make');
  await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
  await sleep(800); // 목 OCR은 곧 끝나므로 짧게(전체 시간 예산이 빠듯하다)
  check('OCR ran on the fixed crop and the other crop, once each',
    JSON.stringify(await page.evaluate(() => window.__ocrCalls)) === JSON.stringify(['/tmp/dw-cap-1.crop2.jpg', '/tmp/dw-cap-2.crop.jpg']),
    JSON.stringify(await page.evaluate(() => window.__ocrCalls)));
  const pdflib = await import('pdf-lib');
  const bytes = await savedBytes(page);
  writeFileSync(path.join(outDir, 'corners-saved.pdf'), bytes);
  const d = await pdflib.PDFDocument.load(bytes);
  const jpegs = [];
  for (const p of d.getPages()) {
    const xo = p.node.Resources().lookup(pdflib.PDFName.of('XObject'), pdflib.PDFDict);
    jpegs.push(Buffer.from(d.context.lookup(xo.entries()[0][1]).contents));
  }
  const px = await page.evaluate(async (b64s) => {
    const out = [];
    for (const b64 of b64s) {
      const bmp = await createImageBitmap(await (await fetch('data:image/jpeg;base64,' + b64)).blob());
      const c = document.createElement('canvas'); c.width = bmp.width; c.height = bmp.height;
      const g = c.getContext('2d'); g.drawImage(bmp, 0, 0);
      out.push(Array.from(g.getImageData(Math.round(bmp.width * 0.12), Math.round(bmp.height * 0.12), 1, 1).data.slice(0, 3)));
    }
    return out;
  }, jpegs.map((b) => b.toString('base64')));
  const dom = ([r, g, b]) => (b > r + 20 && b > g + 20 ? 'blue' : g > r + 20 && g > b + 20 ? 'green' : `?${r},${g},${b}`);
  check('PDF pages: fixed blue crop first, then the untouched green crop', px.length === 2 && dom(px[0]) === 'blue' && dom(px[1]) === 'green', JSON.stringify(px.map(dom)));
  const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
  const doc = await pdfjs.getDocument({ data: new Uint8Array(bytes), useSystemFonts: true }).promise;
  const tc = (await (await doc.getPage(1)).getTextContent()).items.map((i) => i.str).join('');
  check('fixed page carries its OCR line in the PDF', tc.includes('가나다 촬영 글줄'), tc.slice(0, 60));
  await ctx.close();
}

// ── 쪽 정리 화면 단추(좁은 폭·큰 글자): 320px, --fs 1.3에서 de·en·fr·es 단추 글자가 단추 밖으로 나가지 않는다 ──
for (const [tag, lang] of [['de-DE', 'de'], ['en-US', 'en'], ['fr-FR', 'fr'], ['es-ES', 'es']]) {
  if (!mine()) continue;
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true, width: 320, locale: tag });
  await page.evaluate(() => {
    const c = document.createElement('canvas'); c.width = 300; c.height = 400;
    const g = c.getContext('2d'); g.fillStyle = '#3366cc'; g.fillRect(0, 0, 300, 400);
    const b64 = c.toDataURL('image/jpeg', 0.9).split(',')[1];
    window.__scanJpegs = { '/tmp/dw-scan-1.jpg': b64, '/tmp/dw-scan-2.jpg': b64, '/tmp/dw-scan-3.jpg': b64 };
    window.__dwScanNative = {
      ocrPage: async () => [], dewarpPage: async () => { window.__dwCalls = (window.__dwCalls ?? 0) + 1; return null; },
      preciseModelStatus: async () => ({ installed: true, bytes: 0 }), preciseModelDownload: async () => false, preciseModelDelete: async () => {},
    };
    document.documentElement.style.setProperty('--fs', '1.3');
  });
  await page.click('#btn-open');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="scan"]');
  await page.click('[data-act="scan"]');
  await page.waitForSelector('#scan-review:not([hidden])', { timeout: 15000 });
  await page.evaluate(() => document.documentElement.style.setProperty('--fs', '1.3'));
  await sleep(200);
  const fit = await page.evaluate(() => {
    const bad = [];
    const n = document.querySelectorAll('.scanrv-ops button').length;
    for (const b of document.querySelectorAll('.scanrv-ops button')) {
      const cell = b.closest('.scanrv-cell').getBoundingClientRect();
      const r = b.getBoundingClientRect();
      const inner = [...b.querySelectorAll('span')].every((sp) => sp.getBoundingClientRect().right <= r.right + 0.5 && sp.getBoundingClientRect().left >= r.left - 0.5);
      if (b.scrollWidth > b.clientWidth || r.right > cell.right + 0.5 || r.left < cell.left - 0.5 || !inner) bad.push(`${b.dataset.act}:${b.scrollWidth}>${b.clientWidth}`);
    }
    return { n, bad, doc: document.documentElement.scrollWidth <= window.innerWidth };
  });
  check(`ops buttons fit at 320px, --fs 1.3 (${lang})`, fit.n === 9 && fit.bad.length === 0, JSON.stringify(fit));
  check(`no horizontal page scroll in review at 320px (${lang})`, fit.doc);
  const barOverlap = await page.evaluate(() => {
    const rs = ['.scanrv-cancel', '.scanrv-title', '.scanrv-make'].map((q) => document.querySelector(q).getBoundingClientRect());
    const hit = (a, b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
    const clip = ['.scanrv-cancel', '.scanrv-make'].some((q) => { const e = document.querySelector(q); return e.scrollWidth > e.clientWidth; });
    return { overlap: hit(rs[0], rs[1]) || hit(rs[1], rs[2]) || hit(rs[0], rs[2]), clip, right: Math.max(...rs.map((r) => r.right)) <= window.innerWidth };
  });
  check(`header bar items do not overlap or clip at 320px, --fs 1.3 (${lang})`, !barOverlap.overlap && !barOverlap.clip && barOverlap.right, JSON.stringify(barOverlap));
  const heights = await page.evaluate(() => [...document.querySelectorAll('.scanrv-ops button')].map((b) => Math.round(b.getBoundingClientRect().height)));
  // 낱말이 중간에서 꺾이지 않는다: 글자 상자 한 줄 높이(글자 크기의 1.2배 안쪽)로 한 줄에 들어간다
  const oneLine = await page.evaluate(() => [...document.querySelectorAll('.scanrv-move button span')].every((sp) => sp.getBoundingClientRect().height <= parseFloat(getComputedStyle(sp).fontSize) * 1.5));
  check(`move button labels stay on one line at 320px, --fs 1.3 (${lang})`, oneLine);
  check(`ops buttons stay 44px or taller (${lang})`, heights.every((h) => h >= 44), JSON.stringify(heights));
  await shot(page, `scanrv-320-fs13-${lang}`);
  // 빼기 뒤 초점: 다음 쪽의 [빼기]로(없으면 되돌리기)
  await page.locator('.scanrv-cell').nth(0).locator('[data-act="remove"]').click();
  await page.waitForFunction(() => document.querySelectorAll('.scanrv-cell').length === 2);
  const f1 = await page.evaluate(() => { const a = document.activeElement; return `${a?.dataset?.act}@${a?.closest('.scanrv-cell')?.dataset?.n}`; });
  check(`focus moves to the next cell's remove button (${lang})`, f1 === 'remove@2', f1);
  await page.locator('.scanrv-cell').nth(1).locator('[data-act="remove"]').click();
  await page.waitForFunction(() => document.querySelectorAll('.scanrv-cell').length === 1);
  const f2 = await page.evaluate(() => document.activeElement?.className ?? '');
  check(`focus falls back to the undo button when the last page is removed (${lang})`, f2.includes('scanrv-undo-btn'), f2);
  if (lang === 'de') {
    // 펴기 켜 못 편 쪽(null, 정밀 파일 있음): PDF를 만들 때 네이티브 펴기를 한 번 더 부르지 않는다
    await page.click('.scanrv-switch');
    await page.waitForSelector('.scanrv-switch-box:checked');
    // 펴기가 끝날 때까지: 앞에서 2쪽을 빼서 1쪽만 남았으므로, 호출 수가 1 이상에서 더 늘지 않으면 끝난 것이다
    await page.waitForFunction(() => {
      const n = window.__dwCalls ?? 0;
      if (n < 1) { window.__dwLast = 0; window.__dwLastT = 0; return false; }
      if (window.__dwLast === n) return Date.now() - window.__dwLastT > 500;
      window.__dwLast = n; window.__dwLastT = Date.now();
      return false;
    }, null, { timeout: 15000 });
    const before = await page.evaluate(() => window.__dwCalls ?? 0);
    await page.click('.scanrv-make');
    await page.waitForSelector('#viewer:not([hidden])', { timeout: 30000 });
    const after = await page.evaluate(() => window.__dwCalls ?? 0);
    check('PDF stage does not re-run native dewarp for a page the review already tried', before >= 1 && after === before, `${before} -> ${after}`);
    await ctx.close();
    continue;
  }
  await page.click('.scanrv-cancel');
  await page.waitForSelector('.scanrv-sheet:not([hidden])');
  await page.click('[data-act="discard"]');
  await page.waitForSelector('#home:not([hidden])', { timeout: 15000 });
  await ctx.close();
}

// ── 큰 글자(--fs 1.3, 360px): 상단 막대가 커져도 문서 첫 쪽·읽기 도구 줄이 막대 밑으로 가려지지 않는다 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { width: 360 });
  await page.evaluate(() => document.documentElement.style.setProperty('--fs', '1.3'));
  await sleep(400);
  const bar = async () => (await page.locator('.topbar').boundingBox()).y + (await page.locator('.topbar').boundingBox()).height;
  const barBottom = await bar();
  const pageTop = (await page.locator('.page').first().boundingBox()).y;
  check('--fs 1.3 @360: first page starts below the top bar', pageTop >= barBottom - 1, `page ${Math.round(pageTop)} bar ${Math.round(barBottom)}`);
  await shot(page, 'fs13-360-1-viewer');
  await page.click('#btn-reader');
  await sleep(1200);
  const rdTop = (await page.locator('.rd-bar').first().boundingBox()).y;
  check('--fs 1.3 @360: reader tool row starts below the top bar', rdTop >= barBottom - 1, `rd-bar ${Math.round(rdTop)} bar ${Math.round(barBottom)}`);
  await shot(page, 'fs13-360-2-reader');
  await ctx.close();
}

// ── 썸네일 뒷채우기: Office 문서도 열지 않고 홈에서 그림이 생긴다(빌드에서 형식 모듈 import가 404 나던 결함) ──
if (mine()) {
  const { ctx, page } = await openWith('pii-form.docx', { noDoc: true, home: true, extraDocs: ['pii-form.docx'] });
  const ok = await page.waitForFunction(() => document.querySelector('#recents li .thumb img[src^="blob:"]') !== null, null, { timeout: 20000 })
    .then(() => true, () => false);
  check('docx backfill thumb appears on home', ok);
  await ctx.close();
}

// ── 폴더: 만들기·이름 바꾸기·옮기기·지우기·정렬·뒤로·썸네일 ──
if (mine()) {
  const { ctx, page } = await openWith('consent-checkbox.hwp', { noDoc: true, home: true, extraDocs: ['field-trip-form.hwp', 'pii-form.hwp'] });
  const invokeIn = (cmd, a) => page.evaluate(([c, x]) => window.__TAURI_INTERNALS__.invoke(c, x), [cmd, a]);
  const longPress = async (loc) => {
    const box = await page.locator(loc).first().boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await sleep(700);
    await page.mouse.up();
  };
  const folderRow = (name) => `#folder-list li:has(.name:text-is("${name}"))`;
  const subRow = (name) => `#folder-sub-list li:has(.name:text-is("${name}"))`;
  const undoToastText = () => page.evaluate(() => document.querySelector('#undo-toast .undo-msg')?.textContent ?? '');
  const docNames = () => page.evaluate(() => [...document.querySelectorAll('#recents li .name')].map((e) => e.textContent));
  const TINY_PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

  const ids0 = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('list_docs').then((ds) => ds.map((d) => d.id)));
  check('folder: docs on home', ids0.length === 2, ids0.join(','));

  // 새 폴더 만들기 → 빈 폴더 subline
  await page.click('#home-tools [data-tool="new"]');
  await page.waitForSelector('#sheet:not([hidden]) #dw-folder-name');
  await page.fill('#dw-folder-name', '학교');
  await page.click('#sheet [data-act="ok"]');
  await page.waitForSelector('#folder-list li');
  check('folder row with empty subline',
    (await page.textContent('#folder-list li .name')) === '학교'
    && (await page.textContent('#folder-list li .sub')) === '비어 있어요');

  // 폴더 화면: 제목·부제
  await page.click('#folder-list li');
  await page.waitForSelector('#folder-view:not([hidden])');
  check('folder title and top subtitle',
    (await page.textContent('#folder-name')) === '학교' && (await page.textContent('#folder-sub')) === '맨 위');

  // 하위 폴더 → 이름 바꾸기 → 중복 이름 오류
  await page.click('#folder-view [data-tool="new"]');
  await page.waitForSelector('#sheet:not([hidden]) #dw-folder-name');
  await page.fill('#dw-folder-name', '방과후');
  await page.click('#sheet [data-act="ok"]');
  await page.waitForSelector('#folder-sub-list li');
  await longPress(subRow('방과후'));
  await page.waitForSelector('#sheet:not([hidden]) [data-act="rename"]');
  await page.click('#sheet [data-act="rename"]');
  await page.waitForSelector('#sheet:not([hidden]) #dw-folder-name');
  await page.fill('#dw-folder-name', '돌봄');
  await page.click('#sheet [data-act="ok"]');
  await page.waitForFunction(() => document.querySelector('#folder-sub-list li .name')?.textContent === '돌봄');
  check('nested folder renamed', true);
  await page.click('#folder-view [data-tool="new"]');
  await page.waitForSelector('#sheet:not([hidden]) #dw-folder-name');
  await page.fill('#dw-folder-name', '돌봄');
  await page.click('#sheet [data-act="ok"]');
  await page.waitForSelector('#sheet .name-err:not([hidden])');
  check('duplicate name error', ((await page.textContent('#sheet .name-err')) ?? '').includes('같은 이름의 폴더가 있어요'));
  await page.click('#sheet [data-act="cancel"]');

  // 뒤로: 하위 → 상위 → 홈
  await page.click('#folder-sub-list li');
  await page.waitForFunction(() => document.querySelector('#folder-name')?.textContent === '돌봄');
  check('nested subtitle shows parent path', (await page.textContent('#folder-sub')) === '맨 위 › 학교');
  await page.evaluate(() => window.__dwBack());
  await page.waitForFunction(() => document.querySelector('#folder-name')?.textContent === '학교');
  check('back from folder goes to parent', true);
  await page.evaluate(() => window.__dwBack());
  await page.waitForFunction(() => document.querySelector('#folder-view')?.hidden);
  check('back from top folder goes home', true);

  // 썸네일: read_thumb이 자료를 주면 행에 <img>
  await invokeIn('save_thumb', { id: ids0[0], b64: TINY_PNG });
  await page.click('#home-tools [data-tool="sort"]');
  await page.waitForSelector('#sheet:not([hidden]) [data-sort="name"]');
  await page.click('#sheet [data-sort="name"]');
  await page.waitForFunction(() => document.querySelector('#recents li .thumb img[src]') !== null, null, { timeout: 10000 });
  check('row shows img when read_thumb has data',
    (await page.locator('#recents li .thumb img[src]').count()) >= 1
    && ((await page.locator('#recents li .thumb img[src]').first().getAttribute('src')) ?? '').startsWith('blob:'));

  // 뒷채우기로 생긴 썸네일은 목록을 다시 그리지 않아도 행에 붙는다(Mi 8 0.2.4에서 앱을 다시 켜야 보이던 결함)
  await invokeIn('dw_test_clear_thumbs', {});
  const pickSort = async (s) => {
    await page.click('#home-tools [data-tool="sort"]');
    await page.waitForSelector(`#sheet:not([hidden]) [data-sort="${s}"]`);
    await page.click(`#sheet [data-sort="${s}"]`);
  };
  await pickSort('recent');
  await page.waitForFunction(() => document.querySelectorAll('#recents li .thumb img[src]').length === 0, null, { timeout: 5000 });
  const liveThumb = await page.waitForFunction(() => document.querySelector('#recents li .thumb img[src^="blob:"]') !== null, null, { timeout: 20000 })
    .then(() => true, () => false);
  check('backfilled thumb appears without re-render', liveThumb);
  await pickSort('name');

  // 두 문서 고르기 → 학교로 옮기기 → 되돌리기
  await page.click('#home-tools [data-tool="select"]');
  await page.waitForSelector('#select-bottom:not([hidden])');
  await page.locator('#recents li').nth(0).click();
  await page.locator('#recents li').nth(1).click();
  check('two docs selected', (await page.textContent('#select-top .sel-count')) === '2개 고름');
  await page.click('#select-bottom [data-sel="move"]');
  await page.waitForSelector('#sheet:not([hidden]) .mv-tree');
  const schoolId = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('list_folders').then((fs) => fs.find((f) => f.name === '학교').id));
  await page.click(`#sheet .mv-row[data-target="${schoolId}"] .mv-name`);
  await page.waitForFunction(() => !document.querySelector('#undo-toast')?.hidden && (document.querySelector('#undo-toast .undo-msg')?.textContent ?? '').includes('학교'));
  check('move toast names the folder', (await undoToastText()).includes('2개를'));
  const subbed = await page.evaluate(() => [...document.querySelectorAll('#recents li .sub')].map((e) => e.textContent));
  check('moved docs show the folder in the subline', subbed.filter((s) => s.includes('학교')).length === 2, subbed.join(' / '));
  await page.click('#undo-toast .undo-btn');
  await page.waitForFunction(() => [...document.querySelectorAll('#recents li .sub')].every((e) => !e.textContent.includes('학교')));
  check('undo after move brings docs back up', true);

  // 두 문서 지우기 → 알림이 떠 있는 동안 고르기는 이미 끝나 있고, 되돌리면 두 문서가 돌아온다
  const shownDocs = () => page.locator('#recents li:visible').count();
  await page.click('#home-tools [data-tool="select"]');
  await page.locator('#recents li').nth(0).click();
  await page.locator('#recents li').nth(1).click();
  await page.click('#select-bottom [data-sel="del"]');
  await page.waitForFunction(() => !document.querySelector('#undo-toast')?.hidden);
  check('deleting ends selection right away', await page.locator('#select-top').isHidden() && await page.locator('#select-bottom').isHidden());
  check('deleted docs are hidden while undo is offered', (await shownDocs()) === 0, `${await shownDocs()}`);
  await page.click('#undo-toast .undo-btn');
  await sleep(300);
  check('undo after delete brings both docs back', (await shownDocs()) === 2, `${await shownDocs()}`);

  // 문서 하나를 학교에 넣고 폴더만 지우기 → 문서는 위로
  await page.click('#home-tools [data-tool="select"]');
  await page.locator('#recents li').nth(0).click();
  await page.click('#select-bottom [data-sel="move"]');
  await page.waitForSelector('#sheet:not([hidden]) .mv-tree');
  await page.click(`#sheet .mv-row[data-target="${schoolId}"] .mv-name`);
  await page.waitForFunction(() => !document.querySelector('#undo-toast')?.hidden);
  await sleep(4300); // 되돌리기 만료를 기다려 옮기기를 굳힌다
  await longPress(folderRow('학교'));
  await page.waitForSelector('#sheet:not([hidden]) [data-act="remove"]');
  await page.click('#sheet [data-act="remove"]');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="up"]');
  check('two-way delete sheet', ((await page.textContent('#sheet h2')) ?? '').includes('지울까요?'));
  await page.click('#sheet [data-act="up"]');
  await page.waitForFunction(() => ![...document.querySelectorAll('#folder-list li .name')].some((e) => e.textContent === '학교'));
  const namesAfterUp = await docNames();
  check('folder-only delete moves the doc up', namesAfterUp.length === 2, namesAfterUp.join(','));

  // 문서까지 지우기 → 4초 안에 되돌리면 그대로
  await page.click('#home-tools [data-tool="new"]');
  await page.waitForSelector('#sheet:not([hidden]) #dw-folder-name');
  await page.fill('#dw-folder-name', '임시');
  await page.click('#sheet [data-act="ok"]');
  await page.waitForFunction(() => [...document.querySelectorAll('#folder-list li .name')].some((e) => e.textContent === '임시'));
  const tempId = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('list_folders').then((fs) => fs.find((f) => f.name === '임시').id));
  await page.click('#home-tools [data-tool="select"]');
  await page.locator('#recents li').nth(0).click();
  await page.click('#select-bottom [data-sel="move"]');
  await page.waitForSelector('#sheet:not([hidden]) .mv-tree');
  await page.click(`#sheet .mv-row[data-target="${tempId}"] .mv-name`);
  await page.waitForFunction(() => !document.querySelector('#undo-toast')?.hidden);
  await sleep(4300);
  await longPress(folderRow('임시'));
  await page.waitForSelector('#sheet:not([hidden]) [data-act="remove"]');
  await page.click('#sheet [data-act="remove"]');
  await page.waitForSelector('#sheet:not([hidden]) [data-act="all"]');
  await page.click('#sheet [data-act="all"]');
  await page.waitForFunction(() => !document.querySelector('#undo-toast')?.hidden);
  check('delete-with-docs waits for the undo toast', (await undoToastText()).includes('임시'));
  await page.click('#undo-toast .undo-btn');
  const foldersKept = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('list_folders').then((fs) => fs.map((f) => f.name)));
  const docsKept = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('list_docs').then((ds) => ds.length));
  check('undo within 4s keeps the folder and docs', foldersKept.includes('임시') && docsKept === 2, `${foldersKept.join(',')} / ${docsKept} docs`);

  // 화면 사진: 홈·폴더 (밝게·어둡게·큰 글자)
  await shot(page, 'f17-1-home-light');
  await page.evaluate(() => { document.documentElement.dataset.mode = 'dark'; });
  await sleep(300);
  await shot(page, 'f17-2-home-dark');
  await page.evaluate(() => { document.documentElement.style.setProperty('--fs', '1.3'); });
  await sleep(300);
  await shot(page, 'f17-3-home-dark-fs13');
  await page.evaluate(() => { document.documentElement.dataset.mode = 'light'; document.documentElement.style.setProperty('--fs', '1'); });
  await page.click('#folder-list li');
  await page.waitForSelector('#folder-view:not([hidden])');
  await shot(page, 'f17-4-folder-light');
  await page.evaluate(() => { document.documentElement.dataset.mode = 'dark'; document.documentElement.style.setProperty('--fs', '1.3'); });
  await sleep(300);
  await shot(page, 'f17-5-folder-dark-fs13');
  await page.evaluate(() => { document.documentElement.dataset.mode = 'light'; document.documentElement.style.setProperty('--fs', '1'); });

  // 정렬 기억: 이름순 → 다시 켜도 이름순
  await page.evaluate(() => window.__dwBack());
  await page.waitForFunction(() => document.querySelector('#folder-view')?.hidden);
  check('sort button shows name order', ((await page.textContent('#home-tools .sort-name')) ?? '').includes('이름순'));
  check('sort stored', (await page.evaluate(() => localStorage.getItem('dw.sort.home'))) === 'name');
  await page.reload();
  await page.waitForSelector('#home:not([hidden])', { timeout: 30000 });
  await sleep(500);
  check('sort remembered after reload', ((await page.textContent('#home-tools .sort-name')) ?? '').includes('이름순'));
  await ctx.close();
}

await wrapSuite();
await macNoticeSuite();

await browser.close();
server.closeAllConnections();
server.close();
const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
