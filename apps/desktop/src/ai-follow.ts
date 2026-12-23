// 대화 기록의 자동 스크롤 규칙. 사용자가 위로 올려 읽는 동안만 따라가지 않는다.

/** 바닥에서 이만큼 안쪽이면 바닥에 있다고 본다(px). */
const SLACK = 80;

export interface ScrollBox {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}

/**
 * 스크롤이 일어난 뒤에도 새 글을 따라갈지. 글이 늘어 바닥이 멀어진 것만으로는 멈추지 않고,
 * 위로 올렸을 때(`lastTop`보다 작아졌을 때)만 멈춘다. 바닥으로 돌아오면 다시 따라간다.
 */
export function nextFollow(follow: boolean, lastTop: number, box: ScrollBox): boolean {
  if (box.scrollHeight - box.scrollTop - box.clientHeight < SLACK) return true;
  return box.scrollTop < lastTop ? false : follow;
}
