// 공유 시트. 형식 줄은 누르면 고르기만 하고, 보내기 단추는 시트 아래에
// 늘 보인다(화면을 밀지 않아도 엄지가 닿는다). 누르는 횟수는 예전(형식 줄을 누르면 바로 보내기)과
// 같거나 적다: 각 형식 줄 끝의 보내기는 그 형식을 한 번에 보내고, 아래 보내기는 고른 형식을 보낸다.
// 그리기와 고르기 규칙만 담는다(순수 함수). 일은 main.ts의 openShareSheet가 한다.
import { t } from './i18n.ts';
import { escapeHtml } from './reader-model.ts';

/** 'other'는 HWP↔HWPX로 바꿔 보내기. */
export type SendFormat = 'orig' | 'other' | 'pdf';

/** 바꿔 보낼 수 있는 상대 형식. */
export const otherHwp = (ex: string): 'HWP' | 'HWPX' | null => (ex === 'HWP' ? 'HWPX' : ex === 'HWPX' ? 'HWP' : null);

export type SendSheetModel = {
  /** 처음 고른 형식. 매번 "받은 그대로"가 기본이다(매번 묻는다). */
  first: SendFormat;
  formats: { fmt: SendFormat; title: string; sub: string }[];
  /** 사본을 붙였으면 인쇄 줄이 없다(사본이 든 PDF만 보낸다). */
  showPrint: boolean;
  copies: number;
};

/** 확장자 ex와 붙은 사본 수로 시트에 보일 형식 줄을 정한다. textOnly는 isTextOnly(ex)이다.
 *  office.ts를 여기서 부르지 않는다(화면 모듈이라 node 시험이 못 연다). */
export function sendSheetModel(ex: string, copies: number, textOnly = false): SendSheetModel {
  const n = copies;
  const withCopy = n ? t(" · 사본 {n}장이 뒤에 붙어요", { n }) : '';
  const pdfNote = `${t("모양이 그대로 고정돼요.")} ${t("{ex}를 못 여는 사람도 볼 수 있어요", { ex })}`;
  const textOnlyNote = t("글자만 담긴 PDF가 돼요. 서식·그림은 빠져요");
  const formats: SendSheetModel['formats'] = [];
  if (ex === 'PDF') {
    // PDF 원본은 형식 줄 없이 "PDF"만 보인다.
    formats.push({ fmt: 'orig', title: 'PDF', sub: withCopy });
  } else if (!n) {
    formats.push({ fmt: 'orig', title: t("받은 그대로 ({ex})", { ex }), sub: t("받은 그대로의 형식으로 보내요") + withCopy });
  }
  const other = otherHwp(ex);
  if (other && !n) formats.push({ fmt: 'other', title: t("{ex} 파일로", { ex: other }), sub: t("내용을 {ex} 형식으로 바꿔 보내요", { ex: other }) });
  if (ex !== 'PDF') formats.push({ fmt: 'pdf', title: t("PDF로"), sub: `${textOnly ? textOnlyNote : pdfNote}${withCopy}` });
  return { first: formats[0]?.fmt ?? 'pdf', formats, showPrint: !n, copies: n };
}

/** 시트의 글(HTML). name은 이미 파일 이름으로 다듬은 값이다. */
export function sendSheetHtml(m: SendSheetModel, name: string): string {
  const rows = m.formats.map((f, i) => {
    const on = f.fmt === m.first;
    return `<div class="row fmt" role="radio" aria-checked="${on}" tabindex="${i === 0 ? 0 : -1}" data-act="${f.fmt}" data-fmt="${f.fmt}">
      <span class="radio" aria-hidden="true"></span>
      <span class="grow"><span class="t">${escapeHtml(f.title)}</span>${f.sub ? `<span class="s">${escapeHtml(f.sub)}</span>` : ''}</span>
      <button type="button" class="pill-btn quiet send-now" data-send="${f.fmt}" aria-label="${escapeHtml(t("{what} 보내기", { what: f.title }))}">${t("보내기")}</button>
    </div>`;
  }).join('');
  return `<h2>${t("보내기")}</h2>
    <div class="sheet-body">
    ${rows.length > 1 ? `<h3>${t("형식")}</h3>` : ''}
    <div class="group" ${rows.length > 1 ? `role="radiogroup" aria-label="${escapeHtml(t("형식"))}"` : ''}>${rows}</div>
    <div class="group"><div class="box mi-field send-name">
      <label for="send-name">${t("파일 이름")}</label>
      <input id="send-name" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" enterkeyhint="done" value="${escapeHtml(name)}" />
    </div></div>
    <div class="group">
      <button class="row" data-act="attach"><span class="grow"><span class="t">${t("+ 사본 붙이기")}</span><span class="s">${m.copies ? t("{n}장 붙였어요. 더 붙일 수 있어요", { n: m.copies }) : t("신분증·통장 사본을 가려서 문서 뒤에 붙여요")}</span></span></button>
      ${m.copies ? `<button class="row" data-act="unattach"><span class="grow"><span class="t">${t("붙인 사본 빼기")}</span></span></button>` : ''}
    </div>
    </div>
    <div class="sheet-foot">
      <button type="button" class="cap primary send-go" data-act="send">${t("보내기")}</button>
      ${m.showPrint ? `<button type="button" class="row-link send-print" data-act="print"><span>${t("인쇄")}</span>${CHEV}</button>` : ''}
    </div>`;
}

/** 형식 줄(라디오)의 화살표 키: 위·아래·왼쪽·오른쪽은 다음·이전 형식을 고른다. */
export function stepSendFormat(m: SendSheetModel, now: SendFormat, key: string): SendFormat | null {
  if (!['ArrowDown', 'ArrowRight', 'ArrowUp', 'ArrowLeft'].includes(key)) return null;
  const i = m.formats.findIndex((f) => f.fmt === now);
  if (i < 0 || m.formats.length < 2) return null;
  const down = key === 'ArrowDown' || key === 'ArrowRight';
  return m.formats[(i + (down ? 1 : m.formats.length - 1)) % m.formats.length].fmt;
}

const CHEV = '<svg class="chev" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 6l6 6-6 6"/></svg>';
