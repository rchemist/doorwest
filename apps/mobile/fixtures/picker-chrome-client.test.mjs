// PickerChromeClient.kt은 wry의 WebChromeClient(RustWebChromeClient)을 감싼다. 감싼 쪽이 wry가 재정의한
// 콜백을 하나라도 빠뜨리면 그 기능(권한 묻기·사용자 지정 보기·제목·알림창)이 조용히 사라진다.
// 쓰고 있는 wry의 Kotlin 원본과 재정의 목록을 맞춰 본다. 원본을 못 찾으면(cargo 저장소가 없는 기계) 건너뛴다.
// 사용: cd apps/mobile && node --test fixtures/picker-chrome-client.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, globSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { homedir } from 'node:os';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const lock = readFileSync(join(app, 'src-tauri', 'Cargo.lock'), 'utf8');
const wryVer = lock.match(/^name = "wry"\r?\nversion = "([^"]+)"/m)?.[1];
const src = wryVer ? globSync(join(homedir(), '.cargo', 'registry', 'src', '*', `wry-${wryVer}`, 'src', 'android', 'kotlin', 'RustWebChromeClient.kt'))[0] : undefined;
const overrides = (s) => new Set([...s.matchAll(/override fun (\w+)/g)].map((m) => m[1]));

test('PickerChromeClient는 wry WebChromeClient의 재정의를 모두 넘긴다', { skip: !src && `wry ${wryVer ?? '?'} Kotlin 원본 없음` }, () => {
  const base = overrides(readFileSync(src, 'utf8'));
  const mine = overrides(readFileSync(join(app, 'src-tauri', 'gen', 'android', 'app', 'src', 'main', 'java', 'io', 'rchemist', 'doorwest', 'PickerChromeClient.kt'), 'utf8'));
  assert.ok(base.size >= 10, `원본 재정의 ${base.size}개`);
  assert.deepEqual([...base].filter((n) => !mine.has(n)), []);
});

test('사진 고르기는 한 장·사진만 받는 입력에만 쓴다(API 33 이상)', () => {
  const mine = readFileSync(join(app, 'src-tauri', 'gen', 'android', 'app', 'src', 'main', 'java', 'io', 'rchemist', 'doorwest', 'PickerChromeClient.kt'), 'utf8');
  assert.match(mine, /Build\.VERSION\.SDK_INT >= Build\.VERSION_CODES\.TIRAMISU/);
  assert.match(mine, /FileChooserParams\.MODE_OPEN/);
  assert.match(mine, /isCaptureEnabled/);
  assert.match(mine, /MediaStore\.ACTION_PICK_IMAGES/);
  assert.match(mine, /filePathCallback\.onReceiveValue\(/, '취소해도 콜백을 한 번은 부른다(다음 고르기가 막히지 않게)');
});
