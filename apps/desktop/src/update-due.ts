// 새 버전을 언제 확인하나(fixtures/update-due.test.mjs).
const DAY = 24 * 60 * 60 * 1000;

/** 하루에 한 번. 시계가 뒤로 갔으면 다시 확인한다. */
export const isDue = (now: number, last: number | null): boolean => last === null || now - last >= DAY || last > now;

/** 받은 양: "120 / 340 MB". 전체를 모르면 받은 양만. */
export function amount(done: number, total: number | null): string {
  const mb = (n: number): number => Math.round(n / 1_000_000);
  return total ? `${mb(done)} / ${mb(total)} MB` : `${mb(done)} MB`;
}
