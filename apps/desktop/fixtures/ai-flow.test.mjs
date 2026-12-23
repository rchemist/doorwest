// 두 에이전트 흐름: 차례와 지시문, 다음 차례로 넘어가는 조건, 중지.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const { flowSteps, delivered, runFlow } = await import('../src/ai-flow.ts');

const steps = flowSteps('ab12', '한 쪽 안내문', 'claude', 'codex');

/** 차례마다 우편함에 기대한 메시지를 넣는 가짜. `skip` 차례는 아무것도 보내지 않는다. */
function fake({ skip = -1, fail = -1, stopAfter = -1 } = {}) {
  const letters = [];
  const ran = [];
  let stopped = false;
  return {
    ran,
    run: async (step, index) => {
      ran.push(`${step.name}:${step.agent}:${step.role}`);
      if (index !== skip) letters.push({ id: letters.length + 1, ...step.expect, type: step.expect.type ?? 'status' });
      if (index === stopAfter) stopped = true;
      return index !== fail;
    },
    thread: async () => [...letters],
    cancelled: () => stopped,
  };
}

test('작성, 검토, 고치기 차례와 지시문', () => {
  assert.deepEqual(
    steps.map((s) => [s.name, s.agent, s.role]),
    [['draft', 'claude', 'drafter'], ['review', 'codex', 'reviewer'], ['apply', 'claude', 'drafter']],
  );
  for (const step of steps) {
    assert.match(step.prompt, /docId "ab12"/);
    assert.match(step.prompt, /<task>\n한 쪽 안내문\n<\/task>/);
  }
  assert.match(steps[1].prompt, /Do not change the document/);
  assert.match(steps[2].prompt, /type:"worker_done"/);
});

test('세 차례가 모두 돈다', async () => {
  const io = fake();
  assert.equal(await runFlow(steps, io), 'done');
  assert.equal(io.ran.length, 3);
});

test('메시지가 없으면 다음 차례로 가지 않는다', async () => {
  const io = fake({ skip: 1 });
  assert.equal(await runFlow(steps, io), 'no-message');
  assert.equal(io.ran.length, 2);
});

test('턴이 실패하거나 사용자가 멈추면 끝낸다', async () => {
  const failed = fake({ fail: 0 });
  assert.equal(await runFlow(steps, failed), 'failed');
  assert.equal(failed.ran.length, 1);
  const stopped = fake({ stopAfter: 1 });
  assert.equal(await runFlow(steps, stopped), 'stopped');
  assert.equal(stopped.ran.length, 2);
});

test('지난 흐름의 메시지는 이번 차례의 것으로 치지 않는다', () => {
  const old = [{ id: 3, from: 'drafter', to: 'user', type: 'worker_done' }];
  assert.equal(delivered(old, steps[2].expect, 3), false);
  assert.equal(delivered(old, steps[2].expect, 2), true);
  assert.equal(delivered([{ ...old[0], type: 'status' }], steps[2].expect, 0), false);
});
