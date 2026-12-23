// DOCX 보기(읽기 전용): docx-preview(Apache-2.0)가 만든 쪽(section.docx) 하나를 .page 하나로 옮긴다.
// 화면 밖 숨은 상자에서 그린 뒤 쪽마다 옮기고 transform: scale로 화면 폭에 맞춘다. DOM이라 비트맵을
// 비우는 단계가 없고, 긴 문서는 content-visibility: auto로 화면 밖 쪽의 그리기 비용을 줄인다.
// 쪽 나눔은 Word가 저장할 때 남긴 표식(lastRenderedPageBreak)과 명시적 나눔만 따른다.
// 고치기(office-docx-edit.ts): 그리기 전에 word/document.xml의 문단마다 보이지 않는 책갈피 표식을 넣어
// 그린 DOM 문단과 XML 문단을 잇는다. 저장은 원본 ZIP에서 document.xml만 다시 쓴다.
import { renderAsync } from 'docx-preview';
import { t } from './i18n.ts';
import type { OfficeDoc, OfficeUi } from './office-types';
import { setSurface } from './zoom';
import { createDocxEdit, prepareDocx } from './office-docx-edit';
import { REL_NS, resolvePath } from './office-ooxml';
import { docxSource, docxToBlocks } from './reader-docx.ts';

export type Page = { el: HTMLDivElement; inner: HTMLDivElement; section: HTMLElement; w: number; h: number };


export async function open(root: HTMLElement, bytes: Uint8Array, ui: OfficeUi): Promise<OfficeDoc> {
  // 화면 밖에서 실제 크기로 그려 쪽 크기를 잰다(보이지 않지만 배치는 된다).
  const stage = document.createElement('div');
  stage.className = 'docx-stage';
  stage.setAttribute('aria-hidden', 'true');
  // 문서 스타일(<style>)은 문서를 여는 동안 살아 있어야 하므로 root 안 숨은 상자에 둔다.
  const styleHost = document.createElement('div');
  styleHost.className = 'docx-styles';
  styleHost.hidden = true;
  document.body.appendChild(stage);
  // 고치기 준비(문단 표식을 넣은 그리기용 사본). 읽지 못하는 문서면 원본을 그대로 그리고 고치기는 없다.
  let prep: ReturnType<typeof prepareDocx> = null;
  try { prep = prepareDocx(bytes); } catch (e) { console.error('S0 docx edit prepare', e); }
  try {
    await renderAsync(prep?.renderBytes ?? bytes, stage, styleHost, {
      className: 'docx',
      inWrapper: false,
      breakPages: true,
      ignoreLastRenderedPageBreak: false,
      experimental: true,
      renderHeaders: true,
      renderFooters: true,
      renderFootnotes: true,
      renderEndnotes: true,
      renderComments: false,
      renderChanges: false,
      useBase64URL: false, // 그림은 object URL. close()에서 돌려준다.
    });
  } catch (e) {
    stage.remove();
    throw e;
  }
  const sections = Array.from(stage.querySelectorAll<HTMLElement>(':scope > section.docx'));
  if (!sections.length) { stage.remove(); throw new Error(t("쪽이 없어요")); }
  await ui.loadStep(3, 0.96, 400 + sections.length * 30, sections.length);

  // 쪽 크기(배율 1 CSS px)는 그려진 크기로 잰다. 내용이 넘친 쪽은 min-height보다 길 수 있다.
  const sizes = sections.map((s) => ({ w: s.offsetWidth, h: s.offsetHeight }));
  root.replaceChildren(styleHost);
  thickenHairlines(stage); // 문서 스타일이 붙은 뒤에 잰다
  root.classList.add('office-docx');
  const pages: Page[] = sections.map((section, i) => {
    const el = document.createElement('div');
    el.className = 'page docx-page';
    el.dataset.page = String(i);
    const inner = document.createElement('div');
    inner.className = 'docx-inner';
    inner.appendChild(section);
    el.appendChild(inner);
    root.appendChild(el);
    return { el, inner, section, w: sizes[i].w, h: sizes[i].h };
  });
  stage.remove();

  // 배율(폭 맞춤 × 확대 배수)은 zoom.ts가 정한다. 쪽 상자 크기도 zoom.ts가 바꾸고, 여기서는 안쪽 축소 배율을 맞춘다.
  // DOM이라 다시 그릴 비트맵이 없다.
  setSurface({
    count: () => pages.length,
    el: (i) => pages[i].el,
    size: (i) => [pages[i].w, pages[i].h],
    drawn: () => false,
    redraw: () => {},
    drop: () => {},
  }, pages[0].w);

  function relayout() {
    const scale = ui.cssScale();
    root.dataset.scale = String(scale);
    for (const p of pages) {
      p.el.style.width = `${p.w * scale}px`;
      p.el.style.height = `${p.h * scale}px`;
      p.inner.style.width = `${p.w}px`;
      p.inner.style.height = `${p.h}px`;
      p.inner.style.transform = `scale(${scale})`;
    }
  }
  relayout();

  // 찾기: 쪽마다 글자 노드를 모아 한 줄로 잇고(문단이 바뀌면 끊는다), 맞는 곳의 Range 사각형을 쪽 좌표로 바꾼다.
  function search(q: string) {
    const out: { page: number; rects: { x: number; y: number; w: number; h: number }[] }[] = [];
    const needle = q.toLowerCase();
    if (!needle) return out;
    pages.forEach((p, page) => {
      const nodes: Text[] = [];
      const starts: number[] = [];
      let text = '';
      let lastBlock: Element | null = null;
      const walker = document.createTreeWalker(p.section, NodeFilter.SHOW_TEXT);
      for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) {
        if (!n.data) continue;
        const block = n.parentElement?.closest('p, li, td, th, h1, h2, h3, h4, h5, h6') ?? null;
        if (lastBlock && block !== lastBlock) text += '\u0000'; // 문단을 넘어 맞추지 않게 끊는다.
        lastBlock = block;
        starts.push(text.length);
        nodes.push(n);
        text += n.data;
      }
      const hay = text.toLowerCase();
      // 쪽 상자의 화면 배율(확대가 #pages에 걸려 있어도 맞게 잰다)
      const pr = p.el.getBoundingClientRect();
      const k = pr.width / p.w || 1;
      const locate = (pos: number, end: boolean): [Text, number] => {
        // pos가 들어 있는 노드(끝 위치는 앞 노드의 끝에 붙인다)
        let lo = 0, hi = starts.length - 1;
        while (lo < hi) {
          const mid = (lo + hi + 1) >> 1;
          if (starts[mid] < pos || (!end && starts[mid] === pos)) lo = mid; else hi = mid - 1;
        }
        return [nodes[lo], pos - starts[lo]];
      };
      for (let i = hay.indexOf(needle); i >= 0; i = hay.indexOf(needle, i + needle.length)) {
        const [sn, so] = locate(i, false);
        const [en, eo] = locate(i + needle.length, true);
        const range = document.createRange();
        try {
          range.setStart(sn, Math.min(so, sn.length));
          range.setEnd(en, Math.min(eo, en.length));
        } catch { continue; }
        const rects = Array.from(range.getClientRects())
          .filter((r) => r.width > 0 && r.height > 0)
          .map((r) => ({ x: (r.left - pr.left) / k, y: (r.top - pr.top) / k, w: r.width / k, h: r.height / k }));
        if (rects.length) out.push({ page, rects });
      }
    });
    return out;
  }

  // 인쇄: 쪽(section)을 복제해 실제 크기(px → 인쇄 쪽의 mm는 print.ts가 맞춘다) 그대로 넣는다.
  async function printPages() {
    return pages.map((p) => {
      const page = document.createElement('div');
      page.className = 'print-page docx-print';
      page.dataset.w = String(p.w);
      page.dataset.h = String(p.h);
      page.appendChild(p.section.cloneNode(true));
      return page;
    });
  }

  function close() {
    // docx-preview가 만든 그림 object URL을 돌려준다.
    const urls = new Set<string>();
    root.querySelectorAll<HTMLElement>('[src^="blob:"]').forEach((e) => urls.add(e.getAttribute('src')!));
    styleHost.querySelectorAll('style').forEach((s) => {
      for (const m of s.textContent?.matchAll(/url\((["']?)(blob:[^"')]+)\1\)/g) ?? []) urls.add(m[2]);
    });
    urls.forEach((u) => URL.revokeObjectURL(u));
    for (const p of pages) p.el.remove();
    styleHost.remove();
    root.classList.remove('office-docx');
  }

  const edit = prep ? createDocxEdit(prep, pages, relayout) : undefined;

  // 읽기 모드: 원본 XML(고친 내용 포함)의 문단·표·그림을 읽기 모델로. 고치기 준비가 안 된 문서(prep 없음)는 읽기 모드가 없다.
  const read = prep ? (makeUrl: (mime: string, data: Uint8Array) => string) => {
    const part = prep.pkg.part(prep.path);
    if (!part) return null;
    const xml = new XMLSerializer().serializeToString(part.doc.documentElement);
    const rels = new Map<string, string>();
    const relsDoc = prep.pkg.part(`${prep.path.replace(/[^/]+$/, '')}_rels/${prep.path.replace(/^.*\//, '')}.rels`);
    for (const r of Array.from(relsDoc?.doc.getElementsByTagNameNS(REL_NS, 'Relationship') ?? [])) {
      if (r.getAttribute('Id') && r.getAttribute('TargetMode') !== 'External') rels.set(r.getAttribute('Id')!, resolvePath(prep.path, r.getAttribute('Target') ?? ''));
    }
    const urls = new Map<string, string>();
    const MIME: Record<string, string> = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', bmp: 'image/bmp' };
    const imageOf = (rid: string) => {
      const target = rels.get(rid);
      if (!target) return null;
      if (urls.has(target)) return urls.get(target)!;
      const mime = MIME[target.toLowerCase().replace(/^.*\./, '')];
      const data = prep.pkg.files[target];
      if (!mime || !data?.length) return null; // 웹이 못 그리는 형식(emf 등)은 건너뛴다
      const u = makeUrl(mime, data);
      urls.set(target, u);
      return u;
    };
    const styles = prep.pkg.text('word/styles.xml');
    const out = docxSource(docxToBlocks(xml, styles, imageOf), pages.length, () => { for (const u of urls.values()) { try { URL.revokeObjectURL(u); } catch { /* 이미 거둠 */ } } urls.clear(); });
    return out;
  } : undefined;

  return { pages: pages.length, search, printPages, relayout, close, edit, read };
}

// Word 표의 기본 선(0.5pt = 0.67px)을 Chromium(안드로이드)은 계산값 1px로 올려 그리지만 WebKit(iOS)은 0.67px 그대로 둔다.
// 쪽을 transform으로 화면 폭에 맞추면(약 0.45배) 0.3px 선이 되어 iOS에서 표 테두리가 사라진다.
// 1px보다 가는 표 칸·표 테두리를 1px로 올려 두 엔진의 모습을 맞춘다(Chromium에서는 바꿀 것이 없다).
function thickenHairlines(stage: HTMLElement) {
  const SIDES = ['top', 'right', 'bottom', 'left'] as const;
  const fix: [HTMLElement, string][] = [];
  // 다 읽은 다음에 쓴다(읽고 쓰기를 섞으면 칸마다 스타일을 다시 계산한다).
  for (const el of stage.querySelectorAll<HTMLElement>('section.docx table, section.docx td, section.docx th')) {
    const cs = getComputedStyle(el);
    for (const side of SIDES) {
      if (cs.getPropertyValue(`border-${side}-style`) === 'none') continue;
      const w = parseFloat(cs.getPropertyValue(`border-${side}-width`));
      if (w > 0 && w < 1) fix.push([el, `border-${side}-width`]);
    }
  }
  for (const [el, prop] of fix) el.style.setProperty(prop, '1px');
}
