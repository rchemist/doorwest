// 이름 도장 글자 배치(stamp-layout.ts) 시험. 그리기는 headless E2E가 본다.
// 사용: cd apps/mobile && node --test fixtures/stamp-layout.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { layoutStamp, stampName, boxSide, isLatinName, latinLines } = await import(join(app, 'src/stamp-layout.ts'));

test('이름은 공백·기호를 걷고 4자까지', () => {
  assert.equal(stampName(' 김 도어! '), '김도어');
  assert.equal(stampName('남궁민수철'), '남궁민수');
  assert.equal(stampName('  '), '');
  assert.equal(stampName('金道語'), '金道語');
});

test('글자 수별 칸 수와 읽는 순서(오른쪽 열 → 왼쪽 열, 위 → 아래)', () => {
  for (const [name, n] of [['김', 1], ['김도', 2], ['김도어', 4], ['남궁민수', 4]]) assert.equal(layoutStamp(name, 'round').length, n);
  const c3 = layoutStamp('김도어', 'round');
  assert.equal(c3.map((c) => c.ch).join(''), '김도어인');
  assert.ok(c3[0].cx === c3[1].cx && c3[0].cy < c3[1].cy && c3[2].cx < c3[0].cx && c3[2].cy < c3[3].cy);
  const c4 = layoutStamp('남궁민수', 'square');
  assert.ok(c4[0].cx === c4[1].cx && c4[0].cy < c4[1].cy && c4[2].cx < c4[0].cx);
  assert.deepEqual(layoutStamp('', 'round'), []);
});

test('모든 글자가 테두리 안쪽 칸에 들어간다', () => {
  for (const shape of ['round', 'square']) {
    const half = boxSide(shape) / 2;
    for (const name of ['김', '김도', '김도어', '남궁민수']) {
      for (const c of layoutStamp(name, shape)) {
        const r = c.size / 2;
        assert.ok(c.cx - r >= 0.5 - half - 1e-9 && c.cx + r <= 0.5 + half + 1e-9, `${shape} ${name} x`);
        assert.ok(c.cy - r >= 0.5 - half - 1e-9 && c.cy + r <= 0.5 + half + 1e-9, `${shape} ${name} y`);
      }
    }
  }
});

test('영문 이름은 가로 도장: 대문자·20자·두 줄 나누기', () => {
  assert.ok(isLatinName('Alice Kim') && !isLatinName('김Alice') && !isLatinName('金道'));
  assert.equal(stampName('  Alice   Kim! '), 'Alice Kim');
  assert.equal(stampName('A'.repeat(30)).length, 20);
  assert.deepEqual(latinLines('Al Wu'), ['AL WU']);
  assert.deepEqual(latinLines('Jonathan Smith'), ['JONATHAN', 'SMITH']);
  assert.equal(layoutStamp('김도어', 'round')[3].ch, '인');
  assert.equal(layoutStamp('金道語', 'round')[3].ch, '印');
});

test('도장으로 만들 수 없는 글자와 악센트 있는 영문 이름', async () => {
  const { stampUnsupported } = await import(join(app, 'src/stamp-layout.ts'));
  assert.deepEqual(stampUnsupported('김도어'), []);
  assert.deepEqual(stampUnsupported('山田さくら'), ['さ', 'く', 'ら']);
  assert.deepEqual(stampUnsupported('Иван'), ['И', 'в', 'а', 'н']);
  assert.deepEqual(stampUnsupported('Nguyễn Văn An'), []);
  assert.equal(stampName('Nguyễn Văn An'), 'Nguyễn Văn An');
  assert.equal(stampName('Jürgen Müller'), 'Jürgen Müller');
});
