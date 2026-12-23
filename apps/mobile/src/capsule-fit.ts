// 아래 캡슐(고치기·공유·더보기)이 좁은 폰에서 삐져나가지 않게,
// 들어가지 않는 단추를 더보기 시트로 옮기는 순서 정하기(순수 함수).
// 실제 숨기기·시트에 옮기기는 main.ts layoutCapsule이 맡는다.
// 시험은 fixtures/capsule-fit.test.mjs.
export type CapItem = {
  id: string;
  /** 실제 잰 너비(px) */
  width: number;
  /** 낮을수록 중요하다(고치기 0 > 공유 1 …). 넘칠 때 덜 중요한 것부터 더보기로 간다. */
  rank: number;
  /** true면 절대 안 움직인다(더보기). */
  pinned?: boolean;
};

const PAD = 12; // 캡슐 안쪽 여백 6px씩

export function fitCapsule(items: CapItem[], maxWidth: number, gap = 2): { visible: string[]; overflow: string[] } {
  const avail = Math.max(0, maxWidth - PAD);
  const pinned = items.filter((i) => i.pinned);
  const mov = items.filter((i) => !i.pinned).sort((a, b) => a.rank - b.rank);
  const visible = new Set(pinned.map((i) => i.id));
  let used = pinned.reduce((s, i) => s + i.width, 0) + gap * Math.max(0, pinned.length - 1);
  for (const m of mov) {
    const add = (visible.size === 0 ? 0 : gap) + m.width;
    if (used + add > avail) break;
    visible.add(m.id);
    used += add;
  }
  return {
    visible: items.filter((i) => visible.has(i.id)).map((i) => i.id),
    overflow: mov.filter((m) => !visible.has(m.id)).map((m) => m.id),
  };
}
