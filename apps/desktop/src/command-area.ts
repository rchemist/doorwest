// 형식별 명령 영역(`format → command area`). 셸(main.ts)은 형식 이름을 보고
// 여기에서 영역을 받아다 얹기만 한다 — DOCX/XLSX/PDF 영역은 W3에서 이 자리에
// 더하면 되고, 셸은 고치지 않는다.
//
// 지금은 HWP(HWP·HWPX)만 실제 영역이 있고, 다른 형식은 자리 표시 영역이다.
import { HwpCommandArea } from './hwp-command-area';
import { isOfficeKind } from './office';
import { OfficeCommandArea } from './office-command-area';
import { PdfCommandArea } from './pdf/pdf-command-area';
import { t } from './i18n';
import type { DocRecord } from './store';
import type { Tab } from './tabs';

/** 셸이 형식마다 얹는 명령 영역. 탭이 바뀌면 setTab으로 다시 깐다. */
export interface CommandArea {
  readonly element: HTMLElement;
  setTab(tab: Tab | null): void;
  /** 문서 내용·캐럿이 바뀐 뒤 단추 사용 가능 여부(되돌리기·복사 등)를 다시 읽는다. */
  refresh(): void;
  destroy(): void;
}

/** HWP 계열이면 명령 영역을, 아니면 자리 표시를 돌려준다. */
export function createCommandArea(
  kind: DocRecord['kind'],
  hooks: HwpCommandAreaHooks,
): CommandArea {
  if (kind === 'hwp' || kind === 'hwpx') return new HwpCommandArea(hooks);
  if (isOfficeKind(kind)) return new OfficeCommandArea(hooks);
  if (kind === 'pdf') return new PdfCommandArea(hooks);
  return new PlaceholderArea();
}

export interface HwpCommandAreaHooks {
  /** 도구 상자 저장을 누르면 앱 저장 흐름으로 간다. */
  onSave: () => void;
  /** 도구 상자 인쇄·PDF를 누르면 앱 인쇄 흐름으로 간다. */
  onPrint: (mode: 'print' | 'pdf') => void;
  /** 도구 상자·서식 막대 명령을 실행한 뒤(메뉴의 켜짐·체크 갱신). */
  onRan: () => void;
}

class PlaceholderArea implements CommandArea {
  readonly element: HTMLElement;

  constructor() {
    this.element = document.createElement('div');
    this.element.className = 'cmd-placeholder';
    this.element.hidden = true;
  }

  setTab(tab: Tab | null): void {
    const kind = tab?.record.kind;
    const show = kind !== undefined && kind !== 'hwp' && kind !== 'hwpx' && kind !== 'pdf' && !isOfficeKind(kind);
    this.element.hidden = !show;
    if (show) this.element.textContent = t('이 형식의 명령 영역은 다음 단계에서 지원합니다');
    else this.element.replaceChildren();
  }

  refresh(): void {}

  destroy(): void {
    this.element.remove();
  }
}
