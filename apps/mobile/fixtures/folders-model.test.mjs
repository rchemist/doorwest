// 폴더 순수 로직 단위 테스트. 실행: apps/mobile 에서 `node --test fixtures/folders-model.test.mjs`
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  childrenOf, countInSubtree, docFolderOf, docsIn, folderPath, isInSubtree,
  moveDisabledTargets, parentPathLabel, sortDocs, subtreeIds, topLevelDocs, validateFolderName,
} from '../src/folder-model.ts';

const F = (id, name, parent) => ({ id, name, parent, created_at: 1 });
const D = (id, name, folder, opened = 10, modified = 10) =>
  ({ id, name, source: 'picker', opened_at: opened, modified_at: modified, size: 1, folder });

test('이름 검사: 빈 이름·40자 초과·중복(대소문자 무시)', () => {
  assert.equal(validateFolderName('  ', ['학교']), 'name_empty');
  assert.equal(validateFolderName('가'.repeat(41), []), 'name_too_long');
  assert.equal(validateFolderName('가'.repeat(40), []), 'ok');
  assert.equal(validateFolderName('학교', ['학교']), 'name_taken');
  assert.equal(validateFolderName('학 교', ['학교']), 'ok');
  assert.equal(validateFolderName('SCHOOL', ['school']), 'name_taken');
  assert.equal(validateFolderName(' 방과후 ', []), 'ok');
});

test('자식은 이름순, 맨 위는 빈 키', () => {
  const kids = childrenOf([F('b', '나', null), F('a', '가', null), F('c', '다', 'a')]);
  assert.deepEqual(kids.get('').map((f) => f.id), ['a', 'b']);
  assert.deepEqual(kids.get('a').map((f) => f.id), ['c']);
});

test('하위 id 모음과 순환 검사', () => {
  const fs = [F('r', '뿌리', null), F('a', '가', 'r'), F('b', '나', 'a')];
  assert.deepEqual([...subtreeIds(fs, 'a')].sort(), ['a', 'b']);
  assert.equal(isInSubtree(fs, 'b', 'a'), true);
  assert.equal(isInSubtree(fs, 'a', 'a'), false);
  assert.equal(isInSubtree(fs, 'r', 'a'), false);
  assert.deepEqual([...subtreeIds(fs, '없음')], []);
});

test('상위 경로는 맨 위부터, 부제는 상위만', () => {
  const fs = [F('r', '학교', null), F('a', '방과후', 'r')];
  assert.deepEqual(folderPath(fs, 'a').map((f) => f.id), ['r', 'a']);
  assert.equal(parentPathLabel(fs, fs[0], '맨 위'), '맨 위');
  assert.equal(parentPathLabel(fs, fs[1], '맨 위'), '맨 위 › 학교');
});

test('지워진 폴더 id의 문서는 맨 위로', () => {
  const fs = [F('r', '학교', null)];
  assert.equal(docFolderOf(D('d', '문서', '사라짐'), fs), null);
  assert.equal(docFolderOf(D('d', '문서', 'r'), fs), 'r');
  assert.deepEqual(topLevelDocs([D('a', '가', null), D('b', '나', '사라짐'), D('c', '다', 'r')], fs).map((d) => d.id), ['a', 'b']);
  assert.deepEqual(docsIn([D('a', '가', null), D('c', '다', 'r')], fs, 'r').map((d) => d.id), ['c']);
});

test('문서 개수는 하위를 모두 센다', () => {
  const fs = [F('r', '학교', null), F('a', '방과후', 'r')];
  const docs = [D('1', '일', 'r'), D('2', '이', 'a'), D('3', '삼', null), D('4', '사', '사라짐')];
  assert.equal(countInSubtree(docs, fs, 'r'), 2);
  assert.equal(countInSubtree(docs, fs, 'a'), 1);
});

test('정렬: 연 순·이름순·고친 순', () => {
  const docs = [D('b', '나문서', null, 30, 5), D('a', '가문서', null, 20, 50), D('c', '다문서', null, 10, 30)];
  assert.deepEqual(sortDocs(docs, 'recent').map((d) => d.id), ['b', 'a', 'c']);
  assert.deepEqual(sortDocs(docs, 'name').map((d) => d.id), ['a', 'b', 'c']);
  assert.deepEqual(sortDocs(docs, 'modified').map((d) => d.id), ['a', 'c', 'b']);
});

test('옮기기 대상 흐리기: 지금 곳·자기·하위', () => {
  const fs = [F('r', '학교', null), F('a', '방과후', 'r'), F('b', '돌봄', 'a')];
  const off = moveDisabledTargets(fs, [{ folder: 'r' }], [{ id: 'a', parent: 'r' }]);
  assert.equal(off.has('r'), true); // 문서의 지금 곳이자 폴더의 부모
  assert.equal(off.has('a'), true); // 자기 자신
  assert.equal(off.has('b'), true); // 하위
  assert.equal(off.has(null), false); // 맨 위는 된다
});
