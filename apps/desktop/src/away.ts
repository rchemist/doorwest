/** 창이 뒤로 가거나 가려지면 부른다. 그 사이의 조합 끝·손 뗌은 오지 않을 수 있다. 끊는 함수를 돌려준다. */
export function onAway(cb: () => void): () => void {
  const hidden = (): void => {
    if (document.visibilityState === 'hidden') cb();
  };
  window.addEventListener('blur', cb);
  document.addEventListener('visibilitychange', hidden);
  return () => {
    window.removeEventListener('blur', cb);
    document.removeEventListener('visibilitychange', hidden);
  };
}
