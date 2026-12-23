// 문제 알리기: 추적이 없는 앱이라 깨지는 문서를 알 길이 리뷰뿐이다.
// 1점 리뷰 대신 짧은 메일로 알리게 한다. 문서 파일·문서 내용은 나가지 않고,
// 고른 증상·한 줄 설명·앱 버전·UA에서만 얻은 기기·OS 정보만 나간다.
// 더보기의 메뉴 행은 main.ts가 붙이고, 이 모듈은 시트 하나를 책임진다.
import './report.css';
import { getVersion } from '@tauri-apps/api/app';
import { REPORT_MAIL_TO, deviceFromUA, osFromUA, reportMailBody, reportMailto, type ReportDoc } from './report-mail.ts';
import { openExternal } from './external.ts';
import { t, tk } from './i18n.ts';

export { reportMailBody, reportMailto, REPORT_MAIL_TO } from './report-mail.ts';
export type { ReportDoc } from './report-mail.ts';

export type ReportDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
};

const SYMPTOMS = [tk("모양이 달라요"), tk("안 열려요"), tk("저장이 안 돼요"), tk("기타")] as const;
// data-sym·메일에는 한국어 원문 키를 그대로 두고, 화면에만 번역을 보여 준다.

export function openReportSheet(deps: ReportDeps, doc: ReportDoc): void {
  // 기기·OS는 시트를 열 때 UA에서 한 번만 읽는다.
  const os = osFromUA(navigator.userAgent);
  const device = deviceFromUA(navigator.userAgent);
  let symptom = '';
  let version = t("알 수 없음");
  deps.openSheet(
    `<h2>${t("문제 알리기")}</h2>
     <div class="group" role="group" aria-label="${t("증상 고르기")}">
       ${SYMPTOMS.map((s) => `
         <button type="button" class="row" data-sym="${s}" aria-pressed="false">
           <span class="grow"><span class="t">${t(s)}</span></span>
         </button>`).join('')}
     </div>
     <div class="group rp-gap">
       <div class="box mi-field">
         <label for="rp-note">${t("한 줄 설명 (선택)")}</label>
         <input id="rp-note" type="text" maxlength="200" autocomplete="off" placeholder="${t("예: 표가 두 쪽으로 나뉘어요")}" />
       </div>
     </div>
     <h3>${t("보낼 내용")}</h3>
     <div class="group"><div class="rp-preview" data-act="preview"></div></div>
     <p class="foot">${t("문서 파일은 보내지 않아요. 문서를 보내 주시면 고치기 쉬워요. 개인정보가 없는 문서라면 메일에 직접 첨부해 주세요.")}</p>
     <button type="button" class="mi-save rp-send" data-act="send" disabled>${t("메일 앱으로")}</button>
     <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
    (root) => {
      const noteEl = root.querySelector<HTMLInputElement>('#rp-note')!;
      const previewEl = root.querySelector<HTMLElement>('[data-act="preview"]')!;
      const sendBtn = root.querySelector<HTMLButtonElement>('[data-act="send"]')!;
      const answers = () => ({ symptom, note: noteEl.value, version, os, device, doc });
      const render = () => { previewEl.textContent = reportMailBody(answers()); };
      const rows = [...root.querySelectorAll<HTMLButtonElement>('button[data-sym]')];
      for (const row of rows) {
        row.addEventListener('click', () => {
          symptom = row.dataset.sym ?? '';
          for (const r of rows) {
            const on = r === row;
            r.classList.toggle('on', on);
            r.setAttribute('aria-pressed', on ? 'true' : 'false');
          }
          sendBtn.disabled = false;
          render();
        });
      }
      noteEl.addEventListener('input', render);
      render();
      // 앱 버전은 뒤늦게 채운다. 못 구하면 '알 수 없음'으로 보낸다.
      void (async () => {
        try {
          const v = await getVersion();
          if (v) { version = v; render(); }
        } catch { /* 버전을 몰라도 메일은 보낼 수 있다 */ }
      })();
      sendBtn.addEventListener('click', () => {
        const url = reportMailto(answers());
        void (async () => {
          // 바깥 메일 앱으로 연다. 없으면 안내만 띄우고 시트에 머문다(웹뷰를 옮기지 않는다).
          if (!(await openExternal(url))) {
            deps.toast(t("메일 앱을 열지 못했어요. {addr}로 보내 주세요", { addr: REPORT_MAIL_TO }));
            return;
          }
          deps.closeSheet();
        })();
      });
      root.querySelector('[data-act="cancel"]')!.addEventListener('click', () => deps.closeSheet());
    },
  );
}
