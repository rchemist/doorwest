// 안드로이드 시스템 뒤로 가기. MainActivity가 window.__dwBack()을 부르고, false를 받으면 앱을 닫는다.
// 차례: 진행 카드(삼킴) → 스캔 쪽 정리 화면([취소]와 같다) → 시트 → 찾기 막대 → 읽기 화면(쪽 보기로) → 열린 입력 칸 → 고치기 마치기(완료와 같은 길) → 문서에서 홈 → 홈이면 앱 닫기.
// iOS에는 뒤로 가기 단추가 없으므로 이 함수가 불리지 않는다.

export type BackCtx = {
  /** 지금 보이는 화면 */
  screen: () => string;
  editing: () => boolean;
  closeSheet: () => void;
  closeFind: () => void;
  /** 읽기 화면이 열려 있으면 닫고(쪽 보기로) true */
  closeReader?: () => boolean;
  /** 고치기를 마친다(완료 단추와 같은 길) */
  finishEdit: () => void;
  /** 문서 화면에서 홈으로(뒤로 화살표와 같은 길) */
  leaveDoc: () => void;
  /** 정보 화면에서 온 곳으로 */
  leaveAbout: () => void;
  /** 고르는 중이면 끝낸다(끝냈으면 true). 시트 다음으로 먼저 끊는다. */
  closeSelection?: () => boolean;
  /** 폴더 화면에서 상위로(맨 위 폴더면 홈으로). */
  leaveFolder?: () => void;
};

const visible = (sel: string) => {
  const el = document.querySelector<HTMLElement>(sel);
  return !!el && !el.hidden && el.isConnected;
};

export function handleBack(ctx: BackCtx): boolean {
  if (document.querySelector('.dw-progress')) return true; // 저장·여는 중에는 끊지 않는다
  const scanReview = (window as unknown as { __dwScanReviewBack?: () => void }).__dwScanReviewBack;
  if (scanReview) { scanReview(); return true; } // 쪽 정리 화면은 홈 위에 떠 있어 홈보다 먼저 닫는다
  if (visible('#sheet')) { ctx.closeSheet(); return true; }
  if (ctx.closeSelection?.()) return true; // 고르기 막대가 떠 있으면 고르기부터 끝낸다
  if (visible('.findbar')) { ctx.closeFind(); return true; }
  if (ctx.closeReader?.()) return true;
  const a = document.activeElement as HTMLElement | null;
  if (a && a !== document.body && a.matches('input, textarea, [contenteditable="true"]')) { a.blur(); return true; } // 입력 칸은 blur로 넣고 닫힌다
  const s = ctx.screen();
  if (s === 'viewer') {
    if (ctx.editing()) { ctx.finishEdit(); return true; }
    ctx.leaveDoc();
    return true;
  }
  if (s === 'about') { ctx.leaveAbout(); return true; }
  if (s === 'folder') { ctx.leaveFolder?.(); return true; } // 폴더 화면은 상위로, 맨 위 폴더면 홈으로
  return false; // 홈·처음 안내에서는 앱을 닫는다
}

export function installBack(ctx: BackCtx) {
  (window as unknown as { __dwBack: () => boolean }).__dwBack = () => {
    try { return handleBack(ctx); } catch (e) { console.error('S0 back failed', e); return false; }
  };
}
