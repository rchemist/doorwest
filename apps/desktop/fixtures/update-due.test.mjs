import assert from 'node:assert/strict';
import { test } from 'node:test';

import { amount, isDue } from '../src/update-due.ts';

test('a new version is looked for once a day', () => {
  const now = 1_800_000_000_000;
  const hour = 3_600_000;
  assert.equal(isDue(now, null), true);
  assert.equal(isDue(now, now - 23 * hour), false);
  assert.equal(isDue(now, now - 24 * hour), true);
  assert.equal(isDue(now, now + hour), true, 'the clock went back');
});

test('the amount is in MB, with the total when it is known', () => {
  assert.equal(amount(120_400_000, 340_000_000), '120 / 340 MB');
  assert.equal(amount(5_000_000, null), '5 MB');
});
