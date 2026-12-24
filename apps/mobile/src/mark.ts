// 표시 도구: ✓ · ○ · ✕ 그림과 오늘 날짜 글자.
// 그림은 서명과 같은 "놓인 것"(SignImage)으로 문서에 놓인다. 고른 표시와 잉크 색은 이 기기에 기억한다.
import type { SignImage } from './sign';
import { getLocale, intlLocale, t } from './i18n.ts';

export type MarkKind = 'check' | 'circle' | 'cross' | 'date';
export type Ink = 'black' | 'red' | 'blue';
type Deps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
};

const KEY = 'dw.mark.v1';
const INK: Record<Ink, string> = { black: '#111113', red: '#D0302B', blue: '#1F4FD6' };
const INK_LABEL: Record<Ink, string> = { black: t("검정"), red: t("빨강"), blue: t("파랑") };
// 화면 표시용 문구. 기호(✓○✕)는 글자에 두지 않는다(2026-11-26 규칙) — 시트·도구 막대에는
// MARK_ICON의 인라인 SVG를 문구 옆에 그린다.
const LABEL: Record<MarkKind, string> = { check: t("체크"), circle: t("동그라미"), cross: t("가위표"), date: t("오늘 날짜") };
// 시트 문구 옆에 붙일 기호 아이콘(currentColor, 크기는 app.css에서 글자 크기를 따른다). 날짜는 아이콘이 없다.
const MARK_ICON: Partial<Record<MarkKind, string>> = {
  check: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 12.8l5.2 5.2L20 6.4"/></svg>',
  circle: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><circle cx="12" cy="12" r="8.5"/></svg>',
  cross: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12"/><path d="M18 6L6 18"/></svg>',
};
// 놓을 때 폭(mm). ○는 글자를 감싸므로 조금 크다.
const WIDTH_MM: Record<Exclude<MarkKind, 'date'>, number> = { check: 5, circle: 8, cross: 5 };
const SIZE = 120; // 그림 한 변(px). 확대해도 선이 매끈하게 충분히 크게.

const store = {
  get: (k: string) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k: string, v: string) => { try { localStorage.setItem(k, v); } catch { /* 기억만 못 한다 */ } },
};

let kind: MarkKind = 'check';
let ink: Ink = 'black';
try {
  const saved = JSON.parse(store.get(KEY) ?? '{}');
  if (saved.kind in LABEL) kind = saved.kind;
  if (saved.ink in INK) ink = saved.ink;
} catch { /* 처음 쓰거나 기억이 깨졌으면 기본값 */ }

const cache = new Map<string, SignImage>();

function draw(k: Exclude<MarkKind, 'date'>, color: string): SignImage {
  const c = document.createElement('canvas');
  c.width = c.height = SIZE;
  const g = c.getContext('2d')!;
  g.strokeStyle = color;
  g.lineCap = 'round';
  g.lineJoin = 'round';
  const s = SIZE;
  g.beginPath();
  if (k === 'check') {
    g.lineWidth = s * 0.12;
    g.moveTo(s * 0.14, s * 0.54);
    g.lineTo(s * 0.4, s * 0.8);
    g.lineTo(s * 0.88, s * 0.2);
  } else if (k === 'circle') {
    g.lineWidth = s * 0.07;
    g.ellipse(s / 2, s / 2, s * 0.44, s * 0.44, 0, 0, Math.PI * 2);
  } else {
    g.lineWidth = s * 0.12;
    g.moveTo(s * 0.18, s * 0.18);
    g.lineTo(s * 0.82, s * 0.82);
    g.moveTo(s * 0.82, s * 0.18);
    g.lineTo(s * 0.18, s * 0.82);
  }
  g.stroke();
  const b64 = c.toDataURL('image/png').split(',')[1];
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return { bytes, wPx: SIZE, hPx: SIZE, wMm: WIDTH_MM[k], desc: '표시' };
}

/** 표시 그림 하나(PC 앱이 쓴다). */
export const drawMark = (k: Exclude<MarkKind, 'date'>, color: keyof typeof INK = 'black') => draw(k, INK[color]);

/** 지금 고른 표시. */
export const currentMark = () => ({ kind, ink });

// 도구 막대 표시 아이콘(시트 문구 옆 아이콘과 같은 그림). 날짜는 달력 테.
export function markIcon(k: MarkKind): string {
  if (k === 'date') return '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3.5" y="5" width="17" height="15.5" rx="3"/><path d="M3.5 10h17"/><path d="M8 2.5v5"/><path d="M16 2.5v5"/></svg>';
  return MARK_ICON[k] ?? '';
}
/** 지금 고른 잉크 색(#rrggbb). 도구 막대의 잉크 점에 쓴다. */
export const markInkHex = () => INK[ink];

/** 오늘 날짜를 서류에 흔한 꼴로. 한국어는 2026. 11. 24., 다른 언어는 그 언어의 숫자 날짜 꼴
 *  (en 11/24/2026, de 24.11.2026, ja 2026/11/24 …, Intl). */
export function todayText(d = new Date(), locale = getLocale()): string {
  if (locale === 'ko') return `${d.getFullYear()}. ${d.getMonth() + 1}. ${d.getDate()}.`;
  return new Intl.DateTimeFormat(locale === getLocale() ? intlLocale() : locale, { year: 'numeric', month: '2-digit', day: '2-digit' }).format(d);
}

/** 표시 도구가 놓을 것: ✓·○·✕는 그림, 날짜는 글자. */
export function markPayload(): SignImage | string {
  if (kind === 'date') return todayText();
  const key = `${kind}/${ink}`;
  let img = cache.get(key);
  if (!img) { img = draw(kind, INK[ink]); cache.set(key, img); }
  return img;
}

/** 도구 막대 라벨·안내에 붙일 이름. '날짜'는 main.ts가 `=== '날짜'`로 견주는 약속이라 번역하지 않는다. */
export const markShort = () => (kind === 'date' ? '날짜' : LABEL[kind]);

/** 표시 고르기 시트. 모양을 고르면 기억하고 시트를 닫은 뒤 onPick을 부른다. 잉크 색은 시트를 닫지 않고
 *  onInk만 부른다(도구 막대 아이콘의 잉크 점을 다시 그리게). */
export function openMarkSheet(deps: Deps, onPick: () => void, onInk: () => void = () => {}): void {
  const kinds = (Object.keys(LABEL) as MarkKind[]).map((k) =>
    `<button class="row${k === kind ? ' on' : ''}" data-kind="${k}" aria-pressed="${k === kind}"><span class="grow"><span class="t">${MARK_ICON[k] ?? ''}${LABEL[k]}</span>${k === 'date' ? `<span class="s">${todayText()}</span>` : ''}</span></button>`).join('');
  const inks = (Object.keys(INK) as Ink[]).map((i) =>
    `<button type="button" class="ink-dot${i === ink ? ' on' : ''}" data-ink="${i}" aria-label="${INK_LABEL[i]}" aria-pressed="${i === ink}" style="--dot:${INK[i]}"></button>`).join('');
  deps.openSheet(
    `<h2>${t("표시")}</h2>
     <div class="group">${kinds}</div>
     <div class="ink-row"><span>${t("잉크 색")}</span>${inks}</div>
     <p class="foot">${t("고른 뒤 문서를 누르면 그 자리에 놓여요.")}</p>`,
    (root) => {
      const save = () => store.set(KEY, JSON.stringify({ kind, ink }));
      root.querySelectorAll<HTMLElement>('[data-kind]').forEach((b) => b.addEventListener('click', () => {
        kind = b.dataset.kind as MarkKind;
        save();
        deps.closeSheet();
        onPick();
      }));
      root.querySelectorAll<HTMLElement>('[data-ink]').forEach((b) => b.addEventListener('click', () => {
        ink = b.dataset.ink as Ink;
        save();
        root.querySelectorAll<HTMLElement>('[data-ink]').forEach((o) => {
          o.classList.toggle('on', o === b);
          o.setAttribute('aria-pressed', String(o === b));
        });
        onInk();
      }));
    },
  );
}
