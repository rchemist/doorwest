import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { findTemplates, groupTemplates, requestText, themesOf } from '../src/templates.ts';

const root = new URL('../../../templates/', import.meta.url);
const catalog = JSON.parse(readFileSync(new URL('catalog.json', root), 'utf8'));

test('목록의 파일은 모두 있고 적힌 SHA-256과 같다', () => {
  const ids = new Set();
  for (const one of catalog.templates) {
    assert.ok(!ids.has(one.id), one.id);
    ids.add(one.id);
    assert.ok(catalog.kinds.some((k) => k.id === one.kind), one.id);
    assert.ok(one.questions.length && one.previews.length, one.id);
    for (const file of [one.file, one.slots, ...one.previews]) {
      // Rust(templates.rs valid_path)가 받는 이름만 쓴다.
      assert.match(file.path, /^[a-z0-9_-][a-z0-9._-]*(\/[a-z0-9_-][a-z0-9._-]*)*$/);
      const sha = createHash('sha256').update(readFileSync(new URL(file.path, root))).digest('hex');
      assert.equal(sha, file.sha256, file.path);
    }
  }
});

test('종류와 낱말로 찾는다', () => {
  const all = catalog.templates;
  assert.equal(findTemplates(all, '', '').length, all.length);
  assert.ok(findTemplates(all, 'approval', '').every((one) => one.kind === 'approval'));
  assert.deepEqual(findTemplates(all, '', '발표 도면').map((one) => one.id), ['proposal-blueprint']);
  assert.ok(findTemplates(all, '', 'HWPX').length > 0);
  assert.equal(findTemplates(all, '', '없는말').length, 0);
});

test('거른 뒤 서식마다 하나로 묶는다', () => {
  const all = catalog.templates;
  const none = { kind: '', format: '', theme: '', query: '' };
  const groups = groupTemplates(all, none);
  assert.equal(groups.length, new Set(all.map((one) => one.family)).size);
  assert.equal(groups.reduce((sum, one) => sum + one.count, 0), all.length);
  const navy = groupTemplates(all, { ...none, theme: '남색 격식' });
  assert.ok(navy.length > 1 && navy.every((one) => one.count === 1 && one.first.theme === '남색 격식'));
  assert.ok(groupTemplates(all, { ...none, format: 'pptx' }).every((one) => one.first.formats.includes('pptx')));
  // 두루 쓰는 모양이 있으면 그것만, 발표 자료만 남으면 그 모양을 보인다.
  assert.ok(themesOf(all, none).includes('정석') && !themesOf(all, none).includes('설계 도면'));
  assert.ok(themesOf(all, { ...none, format: 'pptx' }).includes('설계 도면'));
});

test('첫 말에는 적은 답만 들어간다', () => {
  const one = { title: '제안서 발표', questions: [{ label: '무엇을 제안하나요?' }, { label: '누구에게 보여 주나요?' }] };
  assert.equal(requestText(one, ['새 창고\n임대', ' ']), '이 템플릿(제안서 발표)의 내용을 채워 줘.\n무엇을 제안하나요? 새 창고 / 임대');
  assert.equal(requestText(one, []), '이 템플릿(제안서 발표)의 내용을 채워 줘.');
});
