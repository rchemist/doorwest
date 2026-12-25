import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AGENT_REFUSED, SaveCancelled, passwordFor, savePlan } from '../src/save-protection.ts';

const person = { interactive: true };
const agent = { interactive: false };
const asker = (answer, seen = []) => ({
  create: async () => (seen.push('create'), answer),
  choose: async () => (seen.push('choose'), answer),
});

test('an unprotected document is written as before, without a question', () => {
  for (const intent of [person, agent, { interactive: true, saveAs: true }]) {
    assert.deepEqual(savePlan(false, null, intent), { kind: 'plain' });
  }
});

test('a protected document keeps the opening password without asking', () => {
  assert.deepEqual(savePlan(true, 'abcde', person), { kind: 'encrypt', password: 'abcde' });
  assert.deepEqual(savePlan(true, 'abcde', agent), { kind: 'encrypt', password: 'abcde' });
  assert.deepEqual(savePlan(true, 'abcde', { interactive: false, saveAs: true }), { kind: 'encrypt', password: 'abcde' });
});

test('a person saving as may choose to drop the password', () => {
  assert.equal(savePlan(true, 'abcde', { interactive: true, saveAs: true }).kind, 'choose');
});

test('without a usable password a person is asked and an agent is refused', () => {
  for (const password of [null, '', 'abcd']) {
    assert.equal(savePlan(true, password, person).kind, 'ask');
    assert.equal(savePlan(true, password, agent).kind, 'refuse');
  }
});

test('plaintext comes only from the unprotected plan or the person choosing it', async () => {
  assert.equal(await passwordFor({ kind: 'plain' }, null), null);
  assert.equal(await passwordFor({ kind: 'ask' }, asker('none')), null);
  assert.equal(await passwordFor({ kind: 'ask' }, asker({ password: 'fghij' })), 'fghij');
  await assert.rejects(passwordFor({ kind: 'ask' }, asker(null)), SaveCancelled);
  await assert.rejects(passwordFor({ kind: 'choose', password: 'abcde' }, asker(null)), SaveCancelled);
  await assert.rejects(passwordFor({ kind: 'ask' }, null));
});

test('an agent is told why and never sees the password', async () => {
  await assert.rejects(passwordFor({ kind: 'refuse' }, asker({ password: 'fghij' })), { message: AGENT_REFUSED });
});
