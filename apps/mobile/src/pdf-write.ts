// PDF 저장: 양식 값과 서명 그림·글상자를 원본 PDF에 기록한다(pdf-lib). 화면(DOM)에 기대지 않는 순수 함수라
// Node 검증 스크립트에서도 그대로 부른다. 평탄화(flatten)는 하지 않는다. 값을 넣고 외관(appearance)을
// 함께 만들어 다른 뷰어에서도 보이게 하고, 양식 칸은 계속 고칠 수 있게 남긴다.
import { PDFDocument, PDFName, PDFBool, PDFTextField, degrees, rgb } from 'pdf-lib';
import type { PDFFont } from 'pdf-lib';
import fontkit from '@pdf-lib/fontkit';

export type FieldEdit =
  | { kind: 'text'; name: string; value: string }
  | { kind: 'check'; name: string; on: boolean }
  | { kind: 'radio'; name: string; value: string };

// 서명 자리: 쪽 번호(0부터)와 PDF 사용자 공간 좌표(pt). x·y는 그림의 화면상 왼쪽 아래 모서리,
// rotate는 쪽의 /Rotate(시계 방향 도). 화면 좌표 → PDF 좌표 변환은 PDF.js viewport가 맡는다.
export type SignPlacement = { page: number; x: number; y: number; w: number; h: number; rotate: number; png: Uint8Array; fmt?: 'png' | 'jpg' };

// 글상자: 쪽 번호(0부터)와 PDF 사용자 공간 좌표(pt). x·y는 글자 바닥선의 왼쪽 끝,
// rotate는 쪽의 /Rotate(시계 방향 도). 화면 좌표 → PDF 좌표 변환은 PDF.js viewport가 맡는다.
export type TextPlacement = { page: number; x: number; y: number; size: number; text: string; rotate: number };

// 넣을 글꼴 종류: 한국어(베트남어·라틴 확장 포함) · 일본어 · 간체 · 번체.
export type FormFontKind = 'kr' | 'jp' | 'sc' | 'tc';

export type WriteResult = { bytes: Uint8Array; fontBytesUsed: boolean; failed: string[]; missingChars: string[] };

// ASCII(0x20~0x7e)뿐이면 글꼴 없이 Helvetica로 충분하다.
const isAsciiOnly = (s: string) => !/[^\x20-\x7e]/.test(s);
// 가나(히라가나·가타카나·반각 가타카나·가나 확장)가 하나라도 있으면 일본어 글자를 쓴다.
const hasKana = (s: string) => /[぀-ヿㇰ-ㇿ｡-ﾟ]/.test(s);
// 한글(완성형·자모·호환 자모)이 하나라도 있으면 한국어 글자를 쓴다.
const hasHangul = (s: string) => /[가-힣ᄀ-ᇿㄱ-ㅎ]/.test(s);

// 글 하나(칸 값 또는 글상자 글)에 쓸 후보 순서. 가나는 jp 먼저, 한글은 kr 먼저, 그 밖은 호출부가 정한
// hanOrder(한자만 있는 글을 어느 글꼴로 먼저 시도할지 — 앱 언어로 정한다)대로 둔다.
const orderFor = (text: string, hanOrder: FormFontKind[]): FormFontKind[] => {
  const first: FormFontKind | null = hasKana(text) ? 'jp' : hasHangul(text) ? 'kr' : null;
  if (!first) return [...hanOrder];
  return [first, ...hanOrder.filter((k) => k !== first)];
};

type LoadedFont = { fk: { hasGlyphForCodePoint(cp: number): boolean }; embedded: PDFFont };

// 글꼴 바이트와 fontkit 객체, embed 결과는 종류별로 한 번만 만들고 재사용한다. 싣지 못한 종류는 null으로
// 기억해 다시 부르지 않는다. 필요한 종류만 load — 쓰지 않는 글꼴은 부르지 않는다.
const loadCache = (load: (kind: FormFontKind) => Promise<Uint8Array>) => {
  const cache = new Map<FormFontKind, LoadedFont | null>();
  let registered = false;
  return { cache, load, get registered() { return registered; }, setRegistered() { registered = true; } };
};
type FontLoader = ReturnType<typeof loadCache>;

/** 글 하나에 쓸 글꼴 종류를 고른다. 모든 글자(공백·줄바꿈 제외)를 가진 첫 후보. 없으면 null. */
async function pickKind(
  doc: PDFDocument, fonts: FontLoader, text: string, hanOrder: FormFontKind[],
): Promise<FormFontKind | null> {
  for (const kind of orderFor(text, hanOrder)) {
    let f = fonts.cache.get(kind);
    if (f === undefined) {
      try {
        if (!fonts.registered) { doc.registerFontkit(fontkit); fonts.setRegistered(); }
        const bytes = await fonts.load(kind);
        f = { fk: fontkit.create(bytes), embedded: await doc.embedFont(bytes, { subset: true }) };
      } catch (err) {
        console.warn('pdf font load failed', kind, err);
        f = null;
      }
      fonts.cache.set(kind, f);
    }
    if (!f) continue;
    let ok = true;
    for (const ch of text) {
      if (/\s/.test(ch)) continue;
      if (!f.fk.hasGlyphForCodePoint(ch.codePointAt(0)!)) { ok = false; break; }
    }
    if (ok) return kind;
  }
  return null;
}

/** failed에 넣은 글에서, 실린 글꼴 어디에도 없는 글자(공백 제외, 중복 없이)를 모은다. */
function collectMissing(fonts: FontLoader, text: string, missing: string[], seen: Set<string>) {
  for (const ch of text) {
    if (/\s/.test(ch) || seen.has(ch)) continue;
    let covered = false;
    for (const f of fonts.cache.values()) {
      if (f?.fk.hasGlyphForCodePoint(ch.codePointAt(0)!)) { covered = true; break; }
    }
    if (!covered) { seen.add(ch); missing.push(ch); }
  }
}

export async function writePdf(
  src: Uint8Array,
  edits: FieldEdit[],
  signs: SignPlacement[],
  texts: TextPlacement[],
  loadFont: (kind: FormFontKind) => Promise<Uint8Array>,
  hanOrder: FormFontKind[] = ['kr', 'sc', 'tc', 'jp'],
): Promise<WriteResult> {
  const doc = await PDFDocument.load(src, { updateMetadata: false });
  const failed: string[] = [];
  const missingChars: string[] = [];
  const seenMissing = new Set<string>();
  const fonts = loadCache(loadFont);
  const embeddedOf = (kind: FormFontKind | null | undefined) => (kind ? fonts.cache.get(kind)?.embedded : undefined);
  const firstEmbedded = () => {
    for (const f of fonts.cache.values()) if (f) return f.embedded;
    return undefined;
  };
  // 글(칸 값·글상자)이 쓸 글꼴 종류. ASCII뿐이면 글꼴 없이(undefined) Helvetica로 간다.
  // 어떤 후보도 모든 글자를 갖지 않으면 null — 그 글상자는 그리지 않고, 그 칸은 값을 넣지 않는다.
  // collect가 참이면 빠진 글자를 missingChars에 모은다(호출부가 failed 처리를 맡는다).
  const kindFor = async (text: string, collect = true): Promise<FormFontKind | null | undefined> => {
    if (isAsciiOnly(text)) return undefined;
    const kind = await pickKind(doc, fonts, text, hanOrder);
    if (kind === null && collect) collectMissing(fonts, text, missingChars, seenMissing);
    return kind;
  };
  if (edits.length) {
    const form = doc.getForm();
    // 칸마다 고른 글꼴을 기억해 외관도 같은 글꼴로 만든다.
    const appearanceFor = new Map<string, PDFFont | undefined>();
    for (const e of edits) {
      try {
        if (e.kind === 'text') {
          const kind = await kindFor(e.value);
          if (kind === null) { failed.push(e.name); continue; } // 값을 넣지 않는다
          form.getTextField(e.name).setText(e.value);
          appearanceFor.set(e.name, embeddedOf(kind));
        } else if (e.kind === 'check') { const c = form.getCheckBox(e.name); if (e.on) c.check(); else c.uncheck(); }
        else {
          // 화면(PDF.js)이 주는 값은 단추의 켜짐 상태 이름이다. 보내기 값(/Opt)이 따로 있는 묶음은 같은 순번의 이름으로 바꾼다.
          const group = form.getRadioGroup(e.name);
          const options = group.getOptions();
          const at = options.includes(e.value) ? -1 : group.acroField.getOnValues().findIndex((v) => v.decodeText() === e.value);
          group.select(options[at] ?? e.value);
        }
      } catch (err) {
        failed.push(e.name);
        console.warn('pdf field write failed', e.name, err);
      }
    }
    const acro = form.acroForm.dict;
    const needAp = String(acro.lookup(PDFName.of('NeedAppearances')) ?? '') === 'true';
    // 원본이 "뷰어가 외관을 다시 그려라"(NeedAppearances)였다면, 손대지 않은 글자 칸도 그 칸 값에 맞는
    // 글꼴로 외관을 미리 만들어 둔다(빈 외관으로 사라지지 않게). 글꼴이 맞는 칸은 앞에서 기억해 뒀다.
    if (needAp && [...fonts.cache.values()].some(Boolean)) {
      for (const f of form.getFields()) if (f instanceof PDFTextField) form.markFieldAsDirty(f.ref);
    }
    if ([...fonts.cache.values()].some(Boolean)) {
      // 칸마다 고른 글꼴로 외관을 만든다. 체크·라디오 칸은 예전처럼 실린 첫 글꼴로 만든다.
      const first = firstEmbedded()!;
      for (const f of form.getFields()) {
        if (!f.needsAppearancesUpdate()) continue;
        try {
          if (f instanceof PDFTextField) {
            // 손대지 않은 칸은 failed에 넣지 않고(collect=false) 예전처럼 실린 첫 글꼴로 외관을 만든다.
            const cur = appearanceFor.get(f.getName()) ?? embeddedOf(await kindFor(f.getText() ?? '', false));
            f.updateAppearances(cur ?? first);
          } else f.defaultUpdateAppearances(first);
        } catch (err) {
          console.warn('pdf appearance failed', err);
        }
      }
      // 한글 외관을 만들었으면 뷰어가 기본 글꼴(Helv)로 외관을 다시 그리지 않게 한다(다시 그리면 한글이 깨진다).
      acro.set(PDFName.of('NeedAppearances'), PDFBool.False);
    } else {
      // 글꼴이 하나도 실리지 않았으면 기존처럼 pdf-lib 기본 처리.
      form.updateFieldAppearances();
    }
  }
  for (const s of signs) {
    const page = doc.getPage(s.page);
    const img = s.fmt === 'jpg' ? await doc.embedJpg(s.png) : await doc.embedPng(s.png);
    page.drawImage(img, { x: s.x, y: s.y, width: s.w, height: s.h, rotate: degrees(s.rotate) });
  }
  // 글상자: 양식 칸과 달리 쪽 내용에 직접 그린다. 저장 뒤에는 다시 고칠 수 없다(F1의 정한 길).
  // 회전된 쪽은 서명과 같이 쪽의 /Rotate만큼 돌려 적는다. 맞는 글꼴이 없으면 그리지 않고 failed에 넣는다.
  for (const t of texts) {
    const page = doc.getPage(t.page);
    try {
      const kind = await kindFor(t.text);
      if (kind === null) { failed.push(t.text); continue; } // 그리지 않는다
      page.drawText(t.text, {
        x: t.x, y: t.y, size: t.size,
        font: embeddedOf(kind), // 없으면 pdf-lib 기본 글꼴. 이 길로 오는 것은 ASCII뿐이다.
        color: rgb(0.067, 0.067, 0.075), // 화면의 #111113
        rotate: degrees(t.rotate),
      });
    } catch (err) {
      failed.push(t.text);
      console.warn('pdf text draw failed', err);
    }
  }
  // 외관은 위에서 직접 만들었으므로 저장 때 기본 글꼴로 다시 만들지 않는다.
  const bytes = await doc.save({ updateFieldAppearances: false });
  return { bytes, fontBytesUsed: [...fonts.cache.values()].some(Boolean), failed, missingChars };
}
