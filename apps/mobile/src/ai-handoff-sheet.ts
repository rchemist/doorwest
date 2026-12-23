// AI에게 넘기기 시트: 번호를 가린 글 + 고른 질문을 복사·공유로 내 AI 앱에 넘긴다.
// 앱 안에 AI 호출·키 입력·서버를 두지 않는다. 문서 글자는 main이 넘긴 getText(기한 찾기와 같은
// 형식별 경로: HWP 쪽 SVG 글자·PDF 글자 조각·Office 화면 글자)로 얻는다.
// 글로·파일로 고르기와 미리 보기·복사는 ai-payload.ts의 공용 조각으로 이룬다.
// 질문 줄은 두 갈래에 모두 보이고, 연결돼 있으면 파일로도 [여기서 물어보기]를 쓴다 —
// 문서는 PDF 첨부로 가고 글에는 질문 한 줄만 담는다. 파일 호출이 막히면 확인 시트와 같은
// 대체(안내 줄 + 보낼 글 미리 보기 + [글로 보내기])로 돌아선다.
import { AI_QUESTIONS, buildHandoffText, maskForHandoff, type AiQuestionId } from './ai-handoff.ts';
import { aiAskSystem, aiCanFallbackToText, aiConfig, aiErrorMessage, aiIsConnected, aiProviderName, type AiAttachment, type AiErrorKind } from './ai-client.ts';
import { aiResultCardHtml, runAiChat, wireAiResultCard } from './ai-ask.ts';
import { copyText, payloadErrNoteHtml, payloadFileNoteHtml, payloadPickerHtml, payloadTextBodyHtml, showPayloadMode, wirePayloadPicker, type PayloadMode } from './ai-payload.ts';
import { getLocale, t } from './i18n.ts';
import { shareText } from './share.ts';

export type AiHandoffDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
  /** 열린 문서 전체 글자. 못 얻으면 null. */
  getText: () => Promise<string | null>;
  /** 문서 전체를 PDF 파일로 OS 공유 화면에 보낸다. 보내기 전 점검·암호 풀기·실패 토스트는 main이 맡는다.
   *  공유 화면을 띄웠으면 true — 시트를 닫는다. false면 그대로 둔다. */
  sendFile: (anchor: DOMRect) => Promise<boolean>;
  /** 파일로 물어볼 PDF를 만든다. 점검·가림·암호 풀기·실패 토스트는 main이 맡는다.
   *  그만두어지면 null — 시트는 그대로 둔다. 없는 호출점은 파일로 물어보기를 눌러도 그대로 있다. */
  buildPdf?: () => Promise<{ path: string; name: string } | null>;
};

const HANDOFF_TITLE = t("AI에게 넘기기");

export async function openAiHandoffSheet(deps: AiHandoffDeps): Promise<void> {
  let raw: string | null;
  try {
    raw = await deps.getText();
  } catch {
    raw = null;
  }
  if (raw == null || !raw.trim()) {
    deps.toast(t("이 문서에서는 글자를 읽지 못했어요"));
    return;
  }
  // 번호는 한 번만 가린다. 보이는 미리 보기와 복사·공유·전송되는 글은 아래 current 한 변수에서 나온다.
  const { masked, count } = maskForHandoff(raw);
  let currentId: AiQuestionId = AI_QUESTIONS[0].id;
  let current = buildHandoffText(AI_QUESTIONS[0].text, masked);
  const chosenQuestion = (): (typeof AI_QUESTIONS)[number] => AI_QUESTIONS.find((x) => x.id === currentId) ?? AI_QUESTIONS[0];

  // 연결돼 있으면 [여기서 물어보기]가 답을 시트 안에 보여 준다. 아니면 지금까지와 같다.
  const connected = await aiIsConnected().catch(() => false);
  const cfg = connected ? await aiConfig().catch(() => null) : null;
  const providerLabel = cfg ? aiProviderName(cfg.provider) : '';
  const notice = connected
    ? t("이 글이 {provider}에 보내져요 · 번호는 가렸어요({n}곳)", { provider: providerLabel, n: count })
    : t("이 글이 내 AI 앱으로 보내져요. 번호는 가렸어요({n}곳)", { n: count });

  const buildPdf = deps.buildPdf;
  // 글로·파일로와 막힘 대체. 대체로 돌아서면 글 모드로 보이고 다시는 파일로를 묻지 않는다.
  let mode: PayloadMode = 'text';
  let fallback: AiErrorKind | null = null;

  const openAnswer = (answer: string): void => {
    deps.openSheet(
      `<h2>${t("AI 답")}</h2>${aiResultCardHtml(t("AI 답"), answer)}`,
      (ans) => wireAiResultCard(ans, answer, deps, () => deps.closeSheet()),
    );
  };
  // 파일로 물어보기: 만들기 한 끗(보내기 전 점검 포함) 후 첨부로 보내고 글에는 질문 한 줄만 담는다.
  // 만드는 동안 점검 시트가 이 시트를 대신 뜨므로, 그만두어지면 같은 상태로 다시 띄운다.
  const askWithFile = async (): Promise<void> => {
    if (!buildPdf) { render(); return; }
    const built = await buildPdf();
    if (!built) { render(); return; }
    runAiChat(deps, {
      system: aiAskSystem(getLocale()),
      text: chosenQuestion().text,
      attachment: { path: built.path, name: built.name } satisfies AiAttachment,
      onResult: openAnswer,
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
      `<h2>${HANDOFF_TITLE}</h2>
       ${fb ? payloadErrNoteHtml(aiErrorMessage(fb)) : ``}
       ${!fb ? payloadPickerHtml({ text: t("글로"), file: t("파일로"), aria: t("보내는 방법") }, mode) : ``}
       <div class="group" role="group" aria-label="${t("질문 고르기")}"${connected ? '' : ' data-when-text'}>
         ${AI_QUESTIONS.map((q) => `
           <button type="button" class="row" data-q="${q.id}" aria-pressed="${q.id === currentId}">
             <span class="grow"><span class="t">${q.label}</span></span>
           </button>`).join('')}
       </div>
       ${payloadTextBodyHtml(notice, t("보낼 글 미리 보기"))}
       ${!fb ? payloadFileNoteHtml([
         t("문서를 PDF로 만들어 보내요. 만들기 전에 번호를 확인해요."),
         t("AI 앱으로 보낼 때는 질문을 AI 앱에서 직접 쓰세요."),
       ]) : ``}
       <div data-act="actions" style="position:sticky;bottom:0;background:var(--bg);padding:8px 0 4px">
         ${fb ? `<button type="button" class="mi-save" data-act="ask" style="min-height:44px">${t("글로 보내기")}</button>
         <button type="button" class="mi-clear" data-act="cancel" style="min-height:44px">${t("그만두기")}</button>` : `
         ${connected ? `<button type="button" class="mi-save" data-act="ask" style="min-height:44px">${t("여기서 물어보기")}</button>` : ''}
         <button type="button" class="mi-save" data-act="send" style="min-height:44px">${t("AI 앱으로 보내기")}</button>
         <button type="button" class="mi-clear" data-act="copy" data-when-text style="min-height:44px">${t("복사하기")}</button>`}
       </div>`,
      (root) => {
        root.querySelector('[data-act="cancel"]')?.addEventListener('click', () => deps.closeSheet());
        const preview = root.querySelector<HTMLElement>('[data-act="preview"]')!;
        const rows = [...root.querySelectorAll<HTMLButtonElement>('button[data-q]')];
        const sync = () => {
          preview.textContent = current;
          for (const r of rows) r.setAttribute('aria-pressed', String((r.dataset.q ?? '') === currentId));
        };
        for (const row of rows) {
          row.addEventListener('click', () => {
            const id = (row.dataset.q ?? AI_QUESTIONS[0].id) as AiQuestionId;
            currentId = (AI_QUESTIONS.find((x) => x.id === id) ?? AI_QUESTIONS[0]).id;
            current = buildHandoffText(chosenQuestion().text, masked);
            sync();
          });
        }
        sync();
        if (!fb) {
          showPayloadMode(root, mode); // 몸통 보임을 고른 갈래에 맞춘다(조각은 글로 보임으로 조립됨)
          wirePayloadPicker(root, (m) => { mode = m; });
        }
        root.querySelector('[data-act="ask"]')?.addEventListener('click', () => {
          // 글로(대체 포함)는 보이는 글을 그대로 물어본다. 파일로는 첨부 + 질문 한 줄.
          if (fb || mode === 'text') {
            runAiChat(deps, { system: aiAskSystem(getLocale()), text: current, onResult: openAnswer });
          } else void askWithFile();
        });
        root.querySelector('[data-act="copy"]')?.addEventListener('click', async () => {
          if (await copyText(current)) deps.toast(t("복사했어요. AI 앱에 붙여 넣으세요"));
          else deps.toast(t("복사하지 못했어요"));
        });
        root.querySelector('[data-act="send"]')?.addEventListener('click', async (e) => {
          // 공유 창 기준 자리(iPad 팝오버)는 await 전에 잡는다(뒤에서는 currentTarget이 null).
          const anchor = (e.currentTarget as HTMLElement).getBoundingClientRect();
          if (mode === 'file') {
            // 파일로: 문서 전체를 PDF로 만들어 보낸다. 점검·가림·실패 토스트는 sendFile이 맡는다.
            if (await deps.sendFile(anchor)) deps.closeSheet();
            return;
          }
          // 파일(.txt)이 아니라 글로 보낸다 — AI 앱은 공유된 글만 받는 경우가 많다.
          if (await shareText(current, HANDOFF_TITLE, anchor)) deps.closeSheet();
          else deps.toast(t("이 기기에서는 보내기를 쓸 수 없어요"));
        });
      },
    );
  };
  render();
}
