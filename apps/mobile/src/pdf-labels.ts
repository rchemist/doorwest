// 쪽 글자 조각으로 칸의 라벨과 글상자 자리를 어림하는 순수 계산. 폰(pdf-edit.ts)과 PC 앱이 함께 쓴다.
import type { PDFPageProxy } from 'pdfjs-dist';

// 쪽 글자 조각 중 라벨 찾기에 필요한 것만(화면 좌표, 배율 1). y는 바닥선, h는 글자 높이.
export type Piece = { str: string; left: number; right: number; y: number; h: number };

// 쪽의 글자 조각을 화면 좌표(배율 1)로 옮겨 둔다. 라벨 찾기에만 쓴다. 읽지 못하면 빈 목록.
export async function pagePieces(page: PDFPageProxy, vp: ReturnType<PDFPageProxy['getViewport']>): Promise<Piece[]> {
  const tc = await page.getTextContent();
  const out: Piece[] = [];
  for (const raw of tc.items as unknown[]) {
    const it = raw as Partial<{ str: unknown; width: unknown; height: unknown; transform: unknown }> | null;
    if (!it || typeof it.str !== 'string' || !it.str.trim()) continue;
    if (typeof it.width !== 'number' || typeof it.height !== 'number' || !Array.isArray(it.transform)) continue;
    // v6에는 사각형 변환이 없어 두 모서리를 각각 바꾼다(collect의 칸 사각형과 같은 길).
    const [x1, y1] = vp.convertToViewportPoint(it.transform[4], it.transform[5]);
    const [x2, y2] = vp.convertToViewportPoint(it.transform[4] + it.width, it.transform[5]);
    out.push({ str: it.str, left: Math.min(x1, x2), right: Math.max(x1, x2), y: Math.max(y1, y2), h: Math.max(1, it.height) });
  }
  return out;
}

// 누른 자리(바닥선 ±80pt) 주변 글자 높이의 중간값이 그 자리의 글자 크기다. 주변에 글자가 없으면 11pt,
// 7~24pt로 잘라 둔다(스캔본의 큰 제목이나 작은 주석에 덜 튀게).
export function nearbySize(pieces: Piece[], y: number): number {
  const hs = pieces.filter((p) => Math.abs(p.y - y) <= 80).map((p) => p.h).sort((a, b) => a - b);
  if (!hs.length) return 11;
  const mid = hs.length >> 1;
  const median = hs.length % 2 ? hs[mid] : (hs[mid - 1] + hs[mid]) / 2;
  return Math.min(24, Math.max(7, median));
}

// 글상자 위쪽 자리. 누른 높이에 글자 줄이 있으면 그 줄의 바닥선에 맞춘다("성명:" 옆에 쓰면 같은 줄에 앉게).
// 저장 때 바닥선은 위 + size*0.85로 잡으므로(finishPdfEdit) 같은 비율로 되짚는다. 줄이 없으면 누른 자리가 글자 가운데.
export function boxTop(pieces: Piece[], tapY: number, size: number): number {
  let best: Piece | null = null;
  for (const p of pieces) {
    if (tapY < p.y - p.h * 1.3 || tapY > p.y + p.h * 0.6) continue; // 그 줄의 글자 높이 안(조금 넉넉히)
    if (!best || Math.abs(p.y - p.h / 2 - tapY) < Math.abs(best.y - best.h / 2 - tapY)) best = p;
  }
  return best ? best.y - size * 0.85 : tapY - size * 0.6;
}

// 칸 바로 왼쪽의 라벨 글자. 같은 줄에서 가까운 조각부터 이어 붙인다("성" + "명"처럼 나뉜 표도 있다).
export function leftLabel(pieces: Piece[], rect: number[]): string | null {
  const fx = rect[0], fy = rect[1], fh = rect[3];
  const line = pieces
    .filter((p) => {
      const overlap = Math.min(fy + fh, p.y + p.h * 0.25) - Math.max(fy, p.y - p.h); // 바닥선 밴드와 칸의 겹침
      return overlap >= Math.min(fh, p.h) * 0.5 && p.right <= fx + 2 && fx - p.right <= 200;
    })
    .sort((a, b) => b.right - a.right); // 칸에서 가까운 것부터
  if (!line.length) return null;
  const parts = [line[0].str];
  let left = line[0].left;
  for (let k = 1; k < line.length && k < 5; k++) {
    if (left - line[k].right > 24) break; // 많이 어긋진 조각은 다른 말로 본다
    parts.unshift(line[k].str);
    left = line[k].left;
  }
  // 조각 사이를 띄운다("Full"+"name"→"Full name"; 한글은 정규화가 공백을 걷어 "성 명"→성명 그대로).
  return parts.join(' ').replace(/\s+/g, ' ').trim() || null;
}

// 칸 바로 위쪽의 가까운 제목·역할 글("■ 학생 정보", "Parent"). 칸 가로 범위에 겹치고
// 바닥선이 칸 위 100pt 안에 든 조각 가운데 가장 낮은 줄을 왼쪽부터 이어 붙인다.
export function aboveLabel(pieces: Piece[], rect: number[]): string | null {
  const [fx, fy, fw] = [rect[0], rect[1], rect[2]];
  const near = pieces
    .filter((p) => {
      if (p.y > fy + 2 || fy - p.y > 100) return false;
      const overlap = Math.min(fx + fw, p.right) - Math.max(fx, p.left);
      return overlap >= Math.min(fw, Math.max(1, p.right - p.left)) * 0.3;
    })
    .sort((a, b) => b.y - a.y); // 칸에서 가까운(낮은) 줄부터
  if (!near.length) return null;
  const top = near[0].y;
  const line = near.filter((p) => Math.abs(p.y - top) <= Math.max(2, p.h * 0.5));
  line.sort((a, b) => a.left - b.left);
  return line.map((p) => p.str).join(' ').replace(/\s+/g, ' ').trim() || null;
}
