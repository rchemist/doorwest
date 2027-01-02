// 템플릿이 쓰는 글꼴을 Office 엔진이 읽는 TTF로 푼다: src-tauri/fonts/ → 앱의 Resources/fonts.
// HWP 편집기에 이미 담은 WOFF2(vendor/rhwp-studio/fonts)가 원본이고, 글리프는 바꾸지 않는다.
// Noto 세 파일은 가변 글꼴에서 굵기만 뽑은 것이라 이름이 "… ExtraLight"·"… Thin"으로 남아 있다. 문서가
// 부르는 이름(Noto Serif KR)으로 찾지 못하므로 이름표만 바로잡는다.
// 푼 파일은 생성물이라 커밋하지 않는다. `pnpm build`가 먼저 돌린다.
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { decompress } from 'wawoff2';

const root = fileURLToPath(new URL('..', import.meta.url));
const from = join(root, 'vendor/rhwp-studio/fonts');
const to = join(root, 'src-tauri/fonts');
const FONTS = [
  'Pretendard-Regular', 'Pretendard-Bold',
  'NotoSansKR-Regular', 'NotoSansKR-Bold',
  'NotoSerifKR-Regular', 'NotoSerifKR-Bold',
  'GowunBatang-Regular', 'GowunBatang-Bold',
  'Happiness-Sans-Title',
];

const FAMILY = { NotoSansKR: 'Noto Sans KR', NotoSerifKR: 'Noto Serif KR' };

/** sfnt의 name 표에서 가족·모양 이름(1·2·4·6)을 바꾸고 16·17을 뺀 사본. 다른 표는 그대로 옮긴다. */
function renamed(font, family, style) {
  const names = { 1: family, 2: style, 4: `${family} ${style}`, 6: `${family.replaceAll(' ', '')}-${style}` };
  const count = font.readUInt16BE(4);
  const tables = Array.from({ length: count }, (_, i) => {
    const at = 12 + i * 16;
    const start = font.readUInt32BE(at + 8);
    return { tag: font.toString('latin1', at, at + 4), data: Buffer.from(font.subarray(start, start + font.readUInt32BE(at + 12))) };
  });
  const name = tables.find((t) => t.tag === 'name');
  const old = name.data;
  const strings = old.readUInt16BE(4);
  const records = Array.from({ length: old.readUInt16BE(2) }, (_, i) => {
    const at = 6 + i * 12;
    const [platform, encoding, language, id, length, offset] = [0, 2, 4, 6, 8, 10].map((n) => old.readUInt16BE(at + n));
    const kept = old.subarray(strings + offset, strings + offset + length);
    const text = names[id];
    const value = text === undefined ? kept : platform === 1 ? Buffer.from(text, 'latin1') : Buffer.from(text, 'utf16le').swap16();
    return { head: [platform, encoding, language, id], value };
  }).filter((r) => r.head[3] !== 16 && r.head[3] !== 17);
  const head = Buffer.alloc(6 + records.length * 12);
  head.writeUInt16BE(records.length, 2);
  head.writeUInt16BE(head.length, 4);
  let offset = 0;
  records.forEach((r, i) => {
    [...r.head, r.value.length, offset].forEach((n, k) => head.writeUInt16BE(n, 6 + i * 12 + k * 2));
    offset += r.value.length;
  });
  name.data = Buffer.concat([head, ...records.map((r) => r.value)]);

  const sum = (data) => {
    let total = 0;
    for (let i = 0; i < data.length; i += 4) total = (total + data.readUInt32BE(i)) >>> 0;
    return total;
  };
  const padded = (data) => Buffer.concat([data, Buffer.alloc((4 - (data.length % 4)) % 4)]);
  const headTable = tables.find((t) => t.tag === 'head').data;
  headTable.writeUInt32BE(0, 8);
  const directory = Buffer.concat([font.subarray(0, 12), Buffer.alloc(count * 16)]);
  let start = directory.length;
  tables.forEach((t, i) => {
    const at = 12 + i * 16;
    directory.write(t.tag, at, 'latin1');
    directory.writeUInt32BE(sum(padded(t.data)), at + 4);
    directory.writeUInt32BE(start, at + 8);
    directory.writeUInt32BE(t.data.length, at + 12);
    start += padded(t.data).length;
  });
  const total = (sum(directory) + tables.reduce((n, t) => (n + sum(padded(t.data))) >>> 0, 0)) >>> 0;
  headTable.writeUInt32BE((0xb1b0afba - total) >>> 0, 8);
  return Buffer.concat([directory, ...tables.map((t) => padded(t.data))]);
}

const script = statSync(fileURLToPath(import.meta.url)).mtimeMs;
mkdirSync(to, { recursive: true });
for (const name of FONTS) {
  const source = join(from, `${name}.woff2`);
  const bytes = readFileSync(source);
  // WOFF2 머리의 flavor: 'OTTO'면 CFF 글꼴이다.
  const target = join(to, `${name}.${bytes.toString('latin1', 4, 8) === 'OTTO' ? 'otf' : 'ttf'}`);
  if (existsSync(target) && statSync(target).mtimeMs >= Math.max(script, statSync(source).mtimeMs)) continue;
  const font = Buffer.from(await decompress(bytes));
  const [file, style] = name.split('-');
  writeFileSync(target, FAMILY[file] ? renamed(font, FAMILY[file], style) : font);
  console.log(`fonts: ${target.slice(root.length)}`);
}
