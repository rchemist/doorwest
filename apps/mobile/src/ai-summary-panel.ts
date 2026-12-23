// AI 요약 옆 패널: 읽기 화면·쪽 보기 어디서든 열리는 오른쪽 옆 패널.
// 닫으면(접으면) "AI 요약" 가장자리 탭만 남아 다시 열 수 있다. 패널은 따로 스크롤된다.
// 확인 시트(보낸 글 === 보인 글, ai-ask.ts)는 그대로 두고, 결과 카드 대신 이 패널에 둔다.
import { aiProviderName } from './ai-client.ts';
import { copyText } from './ai-payload.ts';
import { intlLocale, t } from './i18n.ts';
import { shareText } from './share.ts';

export type SummaryPanelDeps = {
  /** "다시 요약"을 누르면. main이 확인 시트부터 다시 묻고 onResult로 이 패널을 갈아 끼운다. */
  onResummarize: () => void;
  /** 요약이 아직 없을 때 가장자리 탭을 누르면: 저장본을 열거나 확인 시트부터 묻는다(main.summarizeCurrentDoc) */
  onStart: () => void;
  toast: (msg: string) => void;
  /** 공유 글 머리에 붙일 지금 문서 이름 */
  docName: () => string;
};

export type ShownSummary = {
  text: string;
  /** 저장된 요약이면 저장 시각(ms), 방금 받은 것이면 null */
  savedAt: number | null;
  provider: string;
  model: string;
};

export type SummaryPanel = {
  /** 요약을 패널에 두고 연다(탭은 걷는다) */
  show: (s: ShownSummary) => void;
  /** 탭으로 접는다(요약이 있을 때만 탭이 남는다) */
  collapse: () => void;
  /** 문서가 바뀌면 패널·탭을 모두 거둔다 */
  hide: () => void;
  /** AI가 연결돼 있고 글을 읽을 수 있는 문서면 가장자리 탭을 처음부터 둔다(요약의 출입구) */
  setReady: (on: boolean) => void;
  isOpen: () => boolean;
};

export function setupSummaryPanel(deps: SummaryPanelDeps): SummaryPanel {
  const viewer = document.getElementById('viewer') as HTMLElement;
  const panel = document.createElement('aside');
  panel.id = 'ai-sum-panel';
  panel.className = 'ai-sum-panel';
  panel.setAttribute('role', 'complementary');
  panel.setAttribute('aria-label', t("AI 요약"));
  panel.innerHTML = `
    <div class="ai-sum-head">
      <div class="ai-sum-headrow">
        <p class="ai-sum-title">${t("AI 요약")}</p>
        <button type="button" class="ai-sum-x" data-act="sum-close" aria-label="${t("닫기")}">
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>
        </button>
      </div>
      <p class="ai-sum-sub" hidden></p>
    </div>
    <div class="ai-sum-body" tabindex="0"></div>
    <div class="ai-sum-actions">
      <button type="button" class="ai-sum-btn" data-act="sum-again">${t("다시 요약")}</button>
      <button type="button" class="ai-sum-btn" data-act="sum-share">${t("공유")}</button>
      <button type="button" class="ai-sum-btn" data-act="sum-copy">${t("복사하기")}</button>
    </div>`;
  const tab = document.createElement('button');
  tab.type = 'button';
  tab.id = 'ai-sum-tab';
  tab.className = 'ai-sum-tab';
  tab.setAttribute('aria-expanded', 'false');
  tab.setAttribute('aria-label', t("AI 요약"));
  // "AI"를 세로로 누이면 옆으로 눕고 "요약"만 서서 어색하다 → AI는 반짝이 그림, 글은 "요약" 한 낱말만 세로로.
  tab.innerHTML = `<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 2.5l2.1 5.9 5.9 2.1-5.9 2.1L12 18.5l-2.1-5.9L4 10.5l5.9-2.1z"/><path d="M19 15.5l.9 2.6 2.6.9-2.6.9-.9 2.6-.9-2.6-2.6-.9 2.6-.9z"/></svg><span class="ai-sum-tab-t">${t("요약")}</span>`;
  viewer.appendChild(panel);
  viewer.appendChild(tab);
  const body = panel.querySelector<HTMLElement>('.ai-sum-body')!;
  const sub = panel.querySelector<HTMLElement>('.ai-sum-sub')!;
  let text = '';
  let has = false;
  let ready = false;
  const tabShouldShow = () => (has || ready) && !panel.classList.contains('open');

  function render(s: ShownSummary): void {
    text = s.text;
    body.textContent = s.text;
    const who = [s.provider ? aiProviderName(s.provider) : '', s.model].filter(Boolean).join(' · ');
    const when = s.savedAt == null ? '' : t("{date}에 받은 요약", { date: new Date(s.savedAt).toLocaleString(intlLocale()) });
    sub.textContent = [when, who].filter(Boolean).join(' · ');
    sub.hidden = !sub.textContent;
  }

  function open(): void {
    panel.classList.add('open');
    queueMicrotask(() => fitActions());
    panel.setAttribute('aria-hidden', 'false');
    tab.hidden = true;
    tab.setAttribute('aria-expanded', 'true');
  }

  const api: SummaryPanel = {
    show(s) { has = true; render(s); open(); },
    collapse() {
      panel.classList.remove('open');
      panel.setAttribute('aria-hidden', 'true');
      tab.hidden = !(has || ready);
      tab.setAttribute('aria-expanded', 'false');
    },
    hide() {
      has = false;
      ready = false;
      text = '';
      panel.classList.remove('open');
      panel.setAttribute('aria-hidden', 'true');
      tab.hidden = true;
    },
    isOpen: () => panel.classList.contains('open'),
    setReady(on) { ready = on; tab.hidden = !tabShouldShow(); },
  };
  panel.setAttribute('aria-hidden', 'true');
  tab.hidden = true;
  tab.addEventListener('click', () => {
    if (has) { open(); tab.setAttribute('aria-expanded', 'true'); }
    else deps.onStart();
  });
  // 문서(쪽 보기·읽기 화면)를 스크롤하는 동안은 탭을 흐리게 해 글을 덜 가린다. 멈추면 돌아온다.
  let fadeTimer = 0;
  viewer.addEventListener('scroll', () => {
    if (tab.hidden) return;
    tab.classList.add('dim');
    clearTimeout(fadeTimer);
    fadeTimer = window.setTimeout(() => tab.classList.remove('dim'), 900);
  }, { capture: true, passive: true });
  // 단추 줄 배치: 셋이 한 줄에 글자 안 접히고 들어가면 한 줄, 아니면 .stacked(주 단추 한 줄 + 나머지 둘). 고정 폭 기준이 아니라 그린 뒤 잰다.
  const actions = panel.querySelector<HTMLElement>('.ai-sum-actions')!;
  const fitActions = (): void => {
    actions.classList.remove('stacked');
    const btns = Array.from(actions.querySelectorAll<HTMLElement>('.ai-sum-btn'));
    if (btns.some((b) => b.scrollWidth > b.clientWidth + 0.5)) actions.classList.add('stacked');
  };
  fitActions();
  if (typeof ResizeObserver !== 'undefined') new ResizeObserver(fitActions).observe(actions);
  // 글자 배율(--fs)은 html style로 바뀌므로 따로 지켜본다. 글꼴이 늦게 와도 다시 잰다.
  new MutationObserver(fitActions).observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'lang'] });
  void document.fonts?.ready.then(fitActions);
  panel.querySelector('[data-act="sum-close"]')!.addEventListener('click', () => api.collapse());
  panel.querySelector('[data-act="sum-again"]')!.addEventListener('click', () => deps.onResummarize());
  // 공유: 친구(메신저)에게도, 다른 AI 앱(ChatGPT·Claude·Gemini)에도 시스템 공유 창 하나로 보낸다.
  // 문서 이름을 머리에 붙인 글(text/plain)로 보낸다 — 파일이 아니라서 AI 앱도 목록에 뜬다.
  const shareBtn = panel.querySelector<HTMLButtonElement>('[data-act="sum-share"]')!;
  shareBtn.addEventListener('click', async () => {
    const name = deps.docName().trim();
    const body = name ? `${name} · ${t("AI 요약")}\n\n${text}` : text;
    try {
      await shareText(body, t("AI 요약"), shareBtn.getBoundingClientRect());
    } catch {
      deps.toast(t("공유하지 못했어요"));
    }
  });
  panel.querySelector('[data-act="sum-copy"]')!.addEventListener('click', async () => {
    if (await copyText(text)) deps.toast(t("복사했어요"));
    else deps.toast(t("복사하지 못했어요"));
  });
  return api;
}
