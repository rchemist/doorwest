// 읽기 화면의 읽어 주기: 맨 위에 보이는 문단부터 문단(표는 줄·카드) 단위로 차례로 소리 내어 읽고, 읽는 곳에 배경을 칠한다.
// 읽기 시작 때 화면에 그린 문단 전체 글로 문서 언어를 한 번 가려(doc-lang.ts) 그 언어 음성으로 읽는다.
// 그 언어 음성이 없으면 다리가 기본 음성으로 대신 읽는다(fallback, 세션에서 한 번 안내)고, 어떤 음성으로도 못 읽으면 nodata다.
// 읽을 단위는 reader-model이 HTML에 단 data-u 요소와 그 글(Say)이다. 그림·빈 블록은 단위가 아니라 건너뛴다.
// 글자 크기·쪽 보기 전환·읽기 화면 닫기·앱이 뒤로 가면 reader.ts가 stop()을 불러 읽기를 멈춘다. 읽다가 끝에 닿으면 저절로 멈춘다.
// 아직 불러오는 중인 문단이 있으면(more()) 도착하는 대로(added()) 이어 읽는다.
import { splitSay } from './reader-model.ts';
import { t } from './i18n.ts';
import { detectDocLang } from './doc-lang.ts';
import type { DocLang } from './doc-lang.ts';
import { onSpeech, speak, speakStop, speechReady } from './speech.ts';
import type { SpeechEvent } from './speech.ts';

export const RATES = [0.8, 1.0, 1.2];
export const RATE_DEFAULT = 1.0;
const RATE_KEY = 'dw.readRate';
const SLIVER = 28;
// nodata: 문서 언어·기기 기본 언어 어느 음성으로도 읽지 못했다.
export const NO_VOICE_MSG = t("이 기기에서 읽어 줄 음성을 찾지 못했어요");
const FALLBACK_MSG = t("이 언어 음성이 기기에 없어 기본 음성으로 읽어요");

export type Voice = {
  /** 지금 환경에서 읽어 줄 수 있으면 읽기 도구 줄을 보이고, 아니면 숨긴다(읽는 중이면 멈춘다). */
  sync: () => void;
  /** 새로 그린 덩어리의 단위 요소와 글을 맞춘다. */
  register: (chunk: HTMLElement, say: string[]) => void;
  /** 뒤쪽 덩어리가 도착했다: 끝에서 기다리던 읽기를 잇는다. */
  added: () => void;
  stop: () => void;
  isPlaying: () => boolean;
};

type Opts = {
  root: HTMLElement;
  bar: HTMLElement;
  scroll: HTMLElement;
  col: HTMLElement;
  /** 맨 위에 보이는 블록(문단 순번 달린 것) */
  topBlock: () => { el: HTMLElement } | null;
  /** 아직 뒤쪽에 안 그린 문단이 남았는가 */
  more: () => boolean;
  toast: (msg: string) => void;
  store: { get: (k: string) => string | null; set: (k: string, v: string) => void };
};

export function setupVoice(o: Opts): Voice {
  const says = new WeakMap<Element, string>();
  let row: HTMLElement | null = null;
  let play: HTMLButtonElement;
  let rateBtns: HTMLButtonElement[] = [];
  let rate = Number(o.store.get(RATE_KEY));
  if (!RATES.includes(rate)) rate = RATE_DEFAULT;

  let playing = false;
  let waiting = false; // 끝까지 읽었는데 뒤쪽 덩어리가 아직 안 와서 기다리는 중
  let cur: HTMLElement | null = null;
  let pieces: string[] = [];
  let pieceIdx = 0;
  let seq = 0; // 말하기 요청 번호. 지난 요청의 늦은 소식은 번호가 달라 버린다
  let curId = 0;
  let docLang: DocLang = 'ko'; // 이 읽기 세션의 문서 언어(start()에서 한 번 가린다)
  let fallbackToasted = false; // 기본 음성 대신 읽는 안내는 세션에서 한 번만

  const units = () => [...o.col.querySelectorAll<HTMLElement>('[data-u]')].filter((e) => says.has(e));

  function paint() {
    if (!row) return;
    play.innerHTML = playing ? `<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/></svg><span>${t("멈춤")}</span>` : `<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13a1 1 0 0 0 1.5.86l10.5-6.5a1 1 0 0 0 0-1.72L9.5 4.64A1 1 0 0 0 8 5.5z"/></svg><span>${t("읽어 주기")}</span>`;
    play.setAttribute('aria-label', playing ? t("읽기 멈춤") : t("읽어 주기, 보이는 맨 위 문단부터"));
    play.setAttribute('aria-pressed', String(playing));
    rateBtns.forEach((b) => b.setAttribute('aria-checked', String(Number(b.dataset.rate) === rate)));
  }

  function mark(el: HTMLElement | null) {
    o.col.querySelectorAll('.rd-say').forEach((e) => e.classList.remove('rd-say'));
    el?.classList.add('rd-say');
  }

  // 읽는 곳이 화면에 온전히 안 보이면 부드럽게 끌어 온다(이미 보이면 가만 둔다).
  function reveal(el: HTMLElement) {
    const sr = o.scroll.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    if (r.top >= sr.top + 8 && r.bottom <= sr.bottom - 24) return;
    const lead = Math.min(sr.height * 0.2, 120);
    const top = o.scroll.scrollTop + (r.top - sr.top) - lead;
    const calm = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
    o.scroll.scrollTo({ top: Math.max(0, top), behavior: calm ? 'auto' : 'smooth' });
  }

  function stop() {
    const was = playing || waiting;
    playing = false;
    waiting = false;
    curId = 0;
    cur = null;
    pieces = [];
    mark(null);
    if (was) speakStop();
    paint();
  }

  async function say() {
    if (!playing) return;
    const id = ++seq;
    curId = id;
    const ok = await speak(pieces[pieceIdx], rate, id, docLang);
    if (!ok && curId === id) { stop(); o.toast(t("소리 내어 읽지 못했어요")); }
  }

  function begin(el: HTMLElement) {
    cur = el;
    pieces = splitSay(says.get(el) ?? '');
    pieceIdx = 0;
    mark(el);
    reveal(el);
    if (!pieces.length) { advance(); return; }
    void say();
  }

  function advance() {
    if (!playing || !cur) return;
    const all = units();
    const i = all.indexOf(cur);
    const next = i >= 0 ? all[i + 1] : undefined;
    if (next) { waiting = false; begin(next); return; }
    if (o.more()) { waiting = true; return; } // 도착하는 대로 added()가 잇는다
    stop(); // 끝까지 읽었다
  }

  onSpeech((e: SpeechEvent) => {
    if (!playing || e.id !== curId) return;
    if (e.kind === 'end') {
      if (pieceIdx + 1 < pieces.length) { pieceIdx++; void say(); } else advance();
    } else if (e.kind === 'fallback') {
      // 문서 언어 음성이 없어 기본 음성으로 이어 읽는 중. 읽기는 멈추지 않고 세션에서 한 번만 알린다.
      if (!fallbackToasted) { fallbackToasted = true; o.toast(FALLBACK_MSG); }
    } else if (e.kind === 'nodata') { stop(); o.toast(NO_VOICE_MSG); }
    else if (e.kind === 'error') { stop(); o.toast(t("소리 내어 읽지 못했어요")); }
  });

  function start() {
    const all = units();
    if (!all.length) { o.toast(t("읽을 글이 없어요")); return; }
    // 이 세션의 문서 언어: 이미 그린 문단 전체 글로 한 번만 가린다.
    docLang = detectDocLang(all.map((e) => says.get(e) ?? '').join('\n'));
    fallbackToasted = false;
    // 보이는 맨 위 문단(블록)부터: 그 블록 안의 첫 단위, 표라면 위에 걸리지 않고 보이는 첫 줄
    const top = o.topBlock();
    const sr = o.scroll.getBoundingClientRect();
    let first = all[0];
    if (top) {
      const from = all.filter((e) => top.el === e || top.el.contains(e) || !!(top.el.compareDocumentPosition(e) & Node.DOCUMENT_POSITION_FOLLOWING));
      first = from.find((e) => e.getBoundingClientRect().bottom - sr.top >= SLIVER) ?? from[0] ?? all[0];
    }
    playing = true;
    paint();
    begin(first);
  }

  function setRate(r: number) {
    if (r === rate) return;
    rate = r;
    o.store.set(RATE_KEY, String(r));
    paint();
    if (playing && cur && !waiting) { speakStop(); pieceIdx = 0; void say(); } // 바로 새 속도로 이 문단을 다시
  }

  function build() {
    row = document.createElement('div');
    row.className = 'rd-voice';
    row.setAttribute('role', 'group');
    row.setAttribute('aria-label', t("읽어 주기"));
    row.innerHTML = `
      <button type="button" class="rd-play" data-act="play"></button>
      <div class="rd-rates" role="radiogroup" aria-label="${t("읽는 속도")}">
        ${RATES.map((r) => `<button type="button" class="rd-rate" role="radio" data-rate="${r}" aria-label="${t("속도 {rate}배", { rate: r.toFixed(1) })}">${r.toFixed(1)}x</button>`).join('')}
      </div>`;
    o.bar.after(row);
    play = row.querySelector<HTMLButtonElement>('[data-act="play"]')!;
    rateBtns = [...row.querySelectorAll<HTMLButtonElement>('.rd-rate')];
    play.addEventListener('click', () => { if (playing || waiting) stop(); else start(); });
    rateBtns.forEach((b) => b.addEventListener('click', () => setRate(Number(b.dataset.rate))));
    paint();
  }

  return {
    sync() {
      const ready = speechReady();
      if (ready && !row) build();
      if (row) row.hidden = !ready;
      if (!ready) stop();
    },
    register(chunk, say) {
      const els = chunk.querySelectorAll<HTMLElement>('[data-u]');
      if (els.length !== say.length) return; // 어긋나면 이 덩어리는 읽지 않는다(안전)
      els.forEach((e, i) => says.set(e, say[i]));
    },
    added() {
      if (playing && waiting && cur) { waiting = false; advance(); }
    },
    stop,
    isPlaying: () => playing || waiting,
  };
}
