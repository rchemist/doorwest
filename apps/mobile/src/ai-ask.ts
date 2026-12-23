// AI에게 묻기 전 확인: 보내기 전 확인 시트 + 진행 카드 + 결과 카드. 읽기 요약과 더보기가 같이 쓴다.
// 보이는 글과 aiChat에 가는 글은 호출 쪽이 만든 한 변수(text)다. 이 파일은 그 값을 그대로만 둔다.
// 글로·파일로: 파일로는 문서를 PDF로 만들어 첨부로 보낸다. 만들기는 deps.buildPdf(main의
// buildSendPdf — 보내기 전 점검·가리기·암호 풀기 포함)로 받는다. 이 파일은 main을 부르지 않는다.
import { aiCanFallbackToText, aiChat, aiErrorMessage, aiPlainText, type AiAttachment, type AiChatMessage, type AiErrorKind } from './ai-client.ts';
import { copyText, loadPayloadMode, payloadErrNoteHtml, payloadFileNoteHtml, payloadPickerHtml, payloadTextBodyHtml, savePayloadMode, showPayloadMode, wirePayloadPicker, type PayloadMode } from './ai-payload.ts';
import { t } from './i18n.ts';
import { startProgress } from './progress.ts';

export type AiSheetDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
  /** 파일로 보낼 PDF를 만든다. 없는 호출점은 글로만 보낸다. */
  buildPdf?: () => Promise<{ path: string; name: string } | null>;
};

export type AiConfirmOpts = {
  /** 시트 머리(무엇을 하는지: t("AI로 요약하기")) */
  title: string;
  /** 주 단추(누르면 일어날 일: t("요약하기")) */
  sendLabel: string;
  /** 기다리는 동안 진행 카드 머리. 없으면 t("AI가 답하는 중") */
  waitTitle?: string;
  /** 시트 안내에 보이는 제공자 이름(Claude 등) */
  providerLabel: string;
  /** 다시 묻기일 때 맨 위에 붙는 한 줄(예: 이미 받은 요약이 바뀐다는 안내). 없으면 붙이지 않는다. */
  notice?: string;
  /** 번호를 가린 곳 수 */
  count: number;
  /** 미리 보기와 전송이 같이 쓰는 한 변수 */
  text: string;
  /** 시스템 지시(요약·질문별) */
  system: string;
  /** 답 길이 상한(토큰). 없으면 AI_MAX_TOKENS */
  maxTokens?: number;
  /** 파일로 보낼 때 첨부와 함께 가는 짧은 지시(문서 본문은 넣지 않는다). buildPdf와 함께 둘 때만 고르기가 보인다. */
  fileText?: string;
  /** 결과 카드 머리(t("AI 요약")·t("AI 답")) */
  resultTitle: string;
  /** 답을 받으면. 읽기 모드는 읽기 화면 카드, 더보기는 시트 안 답으로 둔다. */
  onResult: (answer: string) => void;
};

/** 결과 카드 한 덩어리. [복사하기]·[닫기]를 단다. */
export function aiResultCardHtml(title: string, answer: string): string {
  return `<div class="ai-card" role="status" aria-live="polite">
    <p class="ai-card-title">${title}</p>
    <div class="ai-card-body" tabindex="0"></div>
    <div class="ai-card-actions">
      <button type="button" class="mi-save" data-act="copy" style="min-height:44px">${t("복사하기")}</button>
      <button type="button" class="mi-clear" data-act="close" style="min-height:44px">${t("닫기")}</button>
    </div>
  </div>`;
}

/** 결과 카드에 글과 단추를 잇는다. 닫으면 onClose(읽기 카드 지우기·시트 닫기). */
export function wireAiResultCard(root: HTMLElement, text: string, deps: Pick<AiSheetDeps, 'toast'>, onClose: () => void): void {
  text = aiPlainText(text);
  const body = root.querySelector<HTMLElement>('.ai-card-body');
  if (body) body.textContent = text;
  root.querySelector('[data-act="copy"]')?.addEventListener('click', async () => {
    if (await copyText(text)) deps.toast(t("복사했어요"));
    else deps.toast(t("복사하지 못했어요"));
  });
  root.querySelector('[data-act="close"]')?.addEventListener('click', onClose);
}

/** 묻는 요청 한 덩어리. attachment가 있으면 첨부 호출(없으면 오늘과 바이트까지 같은 글 호출)이다. */
export type AiChatRun = {
  system: string;
  /** 답 길이 상한(토큰). 없으면 AI_MAX_TOKENS */
  maxTokens?: number;
  /** 사용자 메시지(미리 보기와 같은 변수, 또는 파일 모드의 짧은 지시) */
  text: string;
  /** 파일로 보낼 때만 — {path, name} 한 조각. 바이트는 네이티브가 직접 읽는다. */
  attachment?: AiAttachment;
  waitTitle?: string;
  onResult: (answer: string) => void;
  /** 실패를 화면이 정한다(시트 안 글로 보내기 대체 등). 없으면 종류별 토스트. */
  onError?: (kind: AiErrorKind) => void;
};

/** 진행 카드(0.5초 넘으면, 그만두기 가능)를 띄우고 묻는다. 그만두면 늦은 답을 버린다. */
export function runAiChat(deps: Pick<AiSheetDeps, 'toast'>, run: AiChatRun): void {
  let cancelled = false;
  const p = startProgress({
    title: run.waitTitle ?? t("AI가 답하는 중"),
    delay: 500,
    onCancel: () => { cancelled = true; p.done(); },
  });
  void (async () => {
    await p.ready;
    const messages: AiChatMessage[] = [{ role: 'user', content: run.text }];
    const r = await aiChat({ system: run.system, messages, attachment: run.attachment, maxTokens: run.maxTokens });
    p.done();
    if (cancelled) return; // 늦은 답은 버린다
    if (r.ok) run.onResult(r.text);
    else if (run.onError) run.onError(r.error.kind);
    else deps.toast(aiErrorMessage(r.error.kind));
  })();
}

/** 보내기 전 확인 시트(R10.8b까지). 글로·파일로를 고르고, 보내기는 진행 카드(0.5초 넘으면, 그만두기
 *  가능)를 거쳐 답을 onResult로 둔다. 파일 만들기가 그만두어도 시트는 그대로 있다. */
export async function openAiConfirmSheet(deps: AiSheetDeps, opts: AiConfirmOpts): Promise<void> {
  const { title, sendLabel, waitTitle, providerLabel, notice, count, text, system, maxTokens, fileText, onResult } = opts;
  const buildPdf = deps.buildPdf;
  const supportsFile = !!buildPdf && !!fileText;
  // 마지막으로 쓴 갈래부터 다시 묻는다(이 기기에만 기억). 파일로를 못 쓰는 호출점은 글로만이다.
  let mode: PayloadMode = supportsFile ? loadPayloadMode() : 'text';
  // 파일 호출이 막혔을 때의 대체 안내(file_unsupported·file_too_big·network). 시트를 다시 띄워 보여 준다.
  let fallback: AiErrorKind | null = null;

  const sendText = (): void => {
    savePayloadMode('text');
    runAiChat(deps, {
      system, text, waitTitle, maxTokens,
      onResult: (answer) => { deps.closeSheet(); onResult(answer); },
    });
  };
  const sendFile = async (): Promise<void> => {
    if (!buildPdf) { render(); return; }
    // 만들기는 보내기 전 점검을 포함한 한 끗. 그만두기·실패는 null(이유 토스트는 만드는 쪽이 이미 말했다).
    // 만드는 동안 점검 시트가 이 시트를 대신 뜨므로, 끝나면 같은 상태로 다시 띄운다.
    const built = await buildPdf();
    if (!built) { render(); return; }
    savePayloadMode('file');
    runAiChat(deps, {
      system, text: fileText!, attachment: { path: built.path, name: built.name }, waitTitle, maxTokens,
      onResult: (answer) => { deps.closeSheet(); onResult(answer); },
      onError: (kind) => {
        // 글로 바꿔 보낼 수 있는 실패는 시트 안에서 알리고 [글로 보내기]를 둔다. 그 외는 기존 토스트.
        if (aiCanFallbackToText(kind)) { fallback = kind; mode = 'text'; render(); }
        else deps.toast(aiErrorMessage(kind));
      },
    });
  };

  const render = (): void => {
    const fb = fallback;
    deps.openSheet(
      `<h2>${title}</h2>
       ${notice ? `<p class="foot" data-act="renotice" style="margin-top:0">${notice}</p>` : ``}
       ${fb ? payloadErrNoteHtml(aiErrorMessage(fb)) : ``}
       ${supportsFile && !fb ? payloadPickerHtml({ text: t("글로"), file: t("파일로"), aria: t("보내는 방법") }, mode) : ``}
       ${payloadTextBodyHtml(t("이 글이 {provider}에 보내져요 · 번호는 가렸어요({n}곳)", { provider: providerLabel, n: count }), t("보낼 글 미리 보기"))}
       ${supportsFile && !fb ? payloadFileNoteHtml([
         t("이 문서를 PDF로 만들어 {provider}에 보내요. 만들기 전에 번호를 확인해요.", { provider: providerLabel }),
         t("파일에는 문서 전체가, 글에는 지시 한 줄만 담아요."),
       ]) : ``}
       <div data-act="actions" style="position:sticky;bottom:0;background:var(--bg);padding:8px 0 4px">
         <button type="button" class="mi-save" data-act="send" style="min-height:44px">${fb ? t("글로 보내기") : sendLabel}</button>
         <button type="button" class="mi-clear" data-act="cancel" style="min-height:44px">${t("그만두기")}</button>
       </div>`,
      (root) => {
        // 대체(글로 보내기) 상태에서도 보낼 글을 그대로 보인다 — 보이는 글 = 보내는 글.
        const preview = root.querySelector<HTMLElement>('[data-act="preview"]')!;
        preview.textContent = text;
        // 더 내려 볼 글이 있으면 아래를 흐리게 해 스크롤된다는 걸 보이고, 끝까지 내리면 걷는다.
        const fade = () => preview.classList.toggle('more', preview.scrollTop + preview.clientHeight < preview.scrollHeight - 4);
        requestAnimationFrame(fade);
        preview.addEventListener('scroll', fade, { passive: true });
        if (supportsFile && !fb) {
          showPayloadMode(root, mode); // 기억된 갈래로 열릴 때 몸통도 맞춘다(조각은 글로 보임으로 조립됨)
          wirePayloadPicker(root, (m) => { mode = m; });
        }
        root.querySelector('[data-act="cancel"]')!.addEventListener('click', () => deps.closeSheet());
        root.querySelector('[data-act="send"]')!.addEventListener('click', () => {
          if (fb || mode === 'text') sendText();
          else void sendFile();
        });
      },
    );
  };
  render();
}
