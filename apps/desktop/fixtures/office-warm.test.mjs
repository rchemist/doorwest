import assert from 'node:assert/strict';
import { test } from 'node:test';
import { warmFormats } from '../src/office-warm.ts';

test('최근 문서와 대기 경로에서 Office 모듈만 순서대로 뽑는다', () => {
  assert.deepEqual(warmFormats(['hwp', 'hwpx', 'pdf', 'other']), []);
  assert.deepEqual(warmFormats(['ods', 'xls', 'doc', 'odt', 'ppt', 'odp']), ['xlsx', 'docx', 'pptx']);
  assert.deepEqual(warmFormats(['/a.b/글.DOCX', '표.XLSX', '발표.PPTX']), ['docx', 'xlsx', 'pptx']);
});
