// 되돌리기·다시 하기: 엔진 스냅샷(saveSnapshot·restoreSnapshot)으로 고친 내용을 거슬러 올라간다.
// 스택 운용은 이 파일이 혼자 관장한다. 문서를 바꾸는 모듈은 바꾸기 직전에 recordEdit()만 부른다.
// - 되돌리기 대열: 바꾸기 직전의 모습들. 다시 하기 대열: 되돌린 직전의 모습들.
// - 두 대열이 붙들어 둔 스냅샷은 합쳐 snapshotCapacity() - 2 이하로 유지한다(엔진이
//   내보낸 상한에서 예산을 뺀 값과 같은 계약). 넘치면 가장 오래된 것부터 discard로 치운다.
import type { HwpDocument } from '@rhwp/core';

let undoStack: number[] = []; // 되돌릴 이전 상태(스냅샷 ID)
let redoStack: number[] = []; // 다시 갈 상태(스냅샷 ID)
let onChange: (() => void) | null = null;

const fire = () => onChange?.();

// 스냅샷은 참조하는 곳이 없어지면 저장소에서도 지운다(discardSnapshot 계약).
// 이미 잘렸거나 치워진 ID는 조용히 넘어간다.
function discard(doc: HwpDocument, id: number) {
  try { doc.discardSnapshot(id); } catch { /* 없는 스냅샷을 지우는 요청 */ }
}

function clearStacks(doc: HwpDocument | null) {
  const ids = [...undoStack, ...redoStack];
  undoStack = [];
  redoStack = [];
  if (doc) for (const id of ids) discard(doc, id);
}

// 되돌리기·다시 하기 단추의 활성 상태가 바뀔 때 불린다.
export function onUndoStateChange(cb: () => void): void {
  onChange = cb;
  fire();
}

export const canUndo = () => undoStack.length > 0;
export const canRedo = () => redoStack.length > 0;

// 문서를 바꾸기 직전에 부른다: 지금 모습을 스냅샷으로 붙들어 되돌리기 대열에 올린다.
// 새 편집이 시작됐으니 다시 하기 대열은 무효가 된다. 스냅샷을 못 붙들어도 편집은 막지 않는다.
export function recordEdit(doc: HwpDocument): void {
  while (redoStack.length) discard(doc, redoStack.pop()!); // 새 편집: 다시 하기 대열은 무효(스냅샷 실패와 무관하게)
  let id: number;
  try { id = doc.saveSnapshot(); } catch { fire(); return; }
  const cap = Math.max(0, doc.snapshotCapacity() - 2);
  undoStack.push(id);
  while (undoStack.length + redoStack.length > cap) discard(doc, undoStack.shift()!);
  fire();
}

// 되돌리기: 지금 모습을 다시 하기 대열에 붙들어 두고 직전 모습으로 돌아간다.
export function undo(doc: HwpDocument): boolean {
  const id = undoStack[undoStack.length - 1];
  if (id === undefined) return false;
  try {
    const now = doc.saveSnapshot(); // 되돌아간 뒤에도 지금 모습으로 다시 올 수 있게 붙들어 둔다
    doc.restoreSnapshot(id);
    undoStack.pop();
    redoStack.push(now);
    discard(doc, id); // 돌아왔으니 이 자리는 저장소에서도 치운다
  } catch {
    clearStacks(doc); // 복원에 실패했으면 상태를 더는 보증하지 않는다
    fire();
    return false;
  }
  fire();
  return true;
}

// 다시 하기: 되돌리기의 반대. 지금 모습을 되돌리기 대열에 붙들어 두고 물러난 모습으로 돌아간다.
export function redo(doc: HwpDocument): boolean {
  const id = redoStack[redoStack.length - 1];
  if (id === undefined) return false;
  try {
    const now = doc.saveSnapshot();
    doc.restoreSnapshot(id);
    redoStack.pop();
    undoStack.push(now);
    discard(doc, id);
  } catch {
    clearStacks(doc);
    fire();
    return false;
  }
  fire();
  return true;
}

// 문서를 열거나 닫을 때: 대열을 비우고 그 문서의 스냅샷도 저장소에서 치운다.
export function resetUndo(doc: HwpDocument | null): void {
  clearStacks(doc);
  fire();
}
