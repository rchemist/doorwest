// AI로 보내는 꾸러미의 공용 조각: [글로|파일로] 두 갈래 고르기, 갈래별 몸통, 미리 보기, 복사.
// AI에게 넘기기 시트가 쓰고, 다음 태스크는 같은 조각을 AI 확인 시트에도 꽂는다.
// 여기서는 화면 말을 두지 않는다 — 문구는 모두 부르는 쪽에서 t()로 지어 넘긴다.
// DOM 규약: [data-act="mode"] 안 button[data-mode="text"|"file"], [data-act="text-body"],
// [data-act="file-body"], 글 갈래에만 보일 단추 [data-when-text].

/** 고르기의 두 갈래. */
export type PayloadMode = 'text' | 'file';

/** [글로|파일로] 고르기. labels는 이미 t()로 지은 문구다. aria는 곰곰이 읽어 주는 이름. */
export function payloadPickerHtml(labels: { text: string; file: string; aria?: string }, mode: PayloadMode = 'text'): string {
  const pressed = (m: PayloadMode) => String(m === mode);
  return `<div class="group" role="group"${labels.aria ? ` aria-label="${labels.aria}"` : ''}>` +
    `<div class="box"><div class="seg cols2 mode-seg" data-act="mode">` +
    `<button type="button" data-mode="text" aria-pressed="${pressed('text')}">${labels.text}</button>` +
    `<button type="button" data-mode="file" aria-pressed="${pressed('file')}">${labels.file}</button>` +
    `</div></div></div>`;
}

/** 고른 갈래를 시트에 비춘다: 단추 눌림과 갈래 몸통·[data-when-text]를 맞춘다. */
export function showPayloadMode(root: ParentNode, mode: PayloadMode): void {
  for (const b of root.querySelectorAll<HTMLButtonElement>('button[data-mode]'))
    b.setAttribute('aria-pressed', String(b.dataset.mode === mode));
  const text = root.querySelector<HTMLElement>('[data-act="text-body"]');
  if (text) text.hidden = mode !== 'text';
  const file = root.querySelector<HTMLElement>('[data-act="file-body"]');
  if (file) file.hidden = mode !== 'file';
  for (const el of root.querySelectorAll<HTMLElement>('[data-when-text]')) el.hidden = mode !== 'text';
}

/** 고르기 단추를 잇는다. 갈래가 바뀌면 showPayloadMode로 비추고 onMode로 시트에 알린다. */
export function wirePayloadPicker(root: ParentNode, onMode: (mode: PayloadMode) => void): void {
  root.querySelector('[data-act="mode"]')?.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-mode]');
    if (!b) return;
    const mode: PayloadMode = b.dataset.mode === 'file' ? 'file' : 'text';
    showPayloadMode(root, mode);
    onMode(mode);
  });
}

/** 파일 갈래의 짧은 설명. lines는 이미 t()로 지은 문구다(무엇을 보내는지, 질문은 어디에 쓰는지). */
export function payloadFileNoteHtml(lines: string[]): string {
  return `<div data-act="file-body" hidden>${lines.map((s) => `<p class="foot">${s}</p>`).join('')}</div>`;
}

/** 파일 호출이 막혔을 때의 안내 줄 — 확인 시트·넘기기 시트가 같은 모양으로 쓴다.
 *  message는 이미 aiErrorMessage 등으로 지은 문구다. */
export function payloadErrNoteHtml(message: string): string {
  return `<p class="foot" data-act="errnote" style="margin-top:0">${message}</p>`;
}

/** 글 갈래 몸통(안내 줄 + 미리 보기) — 확인 시트·넘기기 시트가 같은 모양으로 쓴다.
 *  보이는 글과 실제로 보내는 글이 같은 변수에서 나오도록, 미리 보기는 부르는 쪽이 같은 text를 넣는다. */
export function payloadTextBodyHtml(notice: string, previewAria: string): string {
  return `<div data-act="text-body">
       <p class="foot" data-act="notice" style="margin-top:0">${notice}</p>
       ${payloadPreviewHtml(previewAria)}
     </div>`;
}

/** 글 갈래의 미리 보기 칸. ai-ask.ts와 같은 .ai-preview를 쓴다(다른 모양을 두지 않는다). */
export function payloadPreviewHtml(ariaLabel?: string): string {
  return `<div class="group"><div data-act="preview" class="ai-preview" tabindex="0"${ariaLabel ? ` aria-label="${ariaLabel}"` : ''}></div></div>`;
}

/** 클립보드에 글을 쓴다. 막히면(웹뷰 권한) 숨은 칸 선택·복사로 바꾼다. */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    ta.remove();
    return ok;
  }
}

// ── 마지막으로 쓴 갈래 기억: 이 기기 localStorage에만 둔다. 막힌 환경에서도 기본 글로 산다. ──

const MODE_KEY = 'dw.ai-send-mode';

/** 이 기기에 마지막으로 보낸 갈래. 없거나 모르는 값이면 글로. */
export function loadPayloadMode(): PayloadMode {
  try {
    const v = localStorage.getItem(MODE_KEY);
    return v === 'file' ? 'file' : 'text';
  } catch {
    return 'text';
  }
}

/** 보내기를 실제로 눌렀을 때만 저장한다(고르기만 만지고 그만두면 저장하지 않는다). */
export function savePayloadMode(mode: PayloadMode): void {
  try {
    localStorage.setItem(MODE_KEY, mode);
  } catch { /* 저장소가 막혀도 보내기는 한다 */ }
}
