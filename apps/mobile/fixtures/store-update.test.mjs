import assert from 'node:assert/strict';
import { test } from 'node:test';

import { nextCheck } from '../src/store-update-due.ts';

test('the store is asked again after a day, and after a week when the user said later', () => {
  assert.equal(nextCheck(0, 'checked'), 24 * 3_600_000);
  assert.equal(nextCheck(0, 'later'), 7 * 24 * 3_600_000);
});
