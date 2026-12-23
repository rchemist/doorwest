// 합성 OOXML 시험 문서(실제 서류 아님): 개인정보 번호가 든 아주 작은 DOCX·XLSX·PPTX를 만든다.
// make-fixtures.mjs(pii-form.docx)와 office-mask.e2e.mjs가 함께 쓴다.
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(import.meta.url);
const { zipSync, strToU8 } = require(join(dirname(fileURLToPath(import.meta.url)), '../node_modules/fflate'));

const X = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n';
const zip = (files) => zipSync(Object.fromEntries(Object.entries(files).map(([k, v]) => [k, strToU8(v)])));
const RELS = (target, type) => `${X}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/${type}" Target="${target}"/></Relationships>`;

/** 주민번호가 두 run으로 쪼개진 문단, 계좌 문단, 전화 문단(전화는 가리지 않는다). */
export function piiDocx() {
  const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
  const p = (...runs) => `<w:p>${runs.map((t) => `<w:r><w:t xml:space="preserve">${t}</w:t></w:r>`).join('')}</w:p>`;
  return zip({
    '[Content_Types].xml': `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`,
    '_rels/.rels': RELS('word/document.xml', 'officeDocument'),
    'word/document.xml': `${X}<w:document ${W}><w:body>${p('개인정보 확인서')}${p('주민등록번호: 900101-', '1234568')}${p('환급 계좌: 국민 123456-01-123456')}${p('연락처: 010-1234-5678')}<w:sectPr/></w:body></w:document>`,
  });
}

/** 제출 기한 한 줄이 든 가정통신문 DOCX(제출 기한 띠 Office 확인용). */
export function noticeDocx() {
  const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
  const p = (t) => `<w:p><w:r><w:t xml:space="preserve">${t}</w:t></w:r></w:p>`;
  return zip({
    '[Content_Types].xml': `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`,
    '_rels/.rels': RELS('word/document.xml', 'officeDocument'),
    'word/document.xml': `${X}<w:document ${W}><w:body>${p('가을 운동회 안내 (합성 시험 문서)')}${p('참가 신청서는 12월 5일(금)까지 제출해 주세요.')}<w:sectPr/></w:body></w:document>`,
  });
}

/** 읽기 모드 시험용: n쪽(쪽마다 제목 + 본문 문단 6개 + 쪽 나눔). 시험 중에 만들어 쓰고 저장소엔 두지 않는다. */
export function pagedDocx(n) {
  const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
  const p = (t, rpr = '') => `<w:p><w:r>${rpr ? `<w:rPr>${rpr}</w:rPr>` : ''}<w:t xml:space="preserve">${t}</w:t></w:r></w:p>`;
  let body = '';
  for (let i = 1; i <= n; i++) {
    body += p(`${i}쪽 제목`, '<w:b/><w:sz w:val="32"/>') + p(`${i}쪽 첫 문단입니다. 읽기 모드 시험용 합성 글입니다.`) + p(`${i}쪽 둘째 문단입니다.`) + [3, 4, 5, 6].map((k) => p(`${i}쪽 ${k}번째 문단입니다. 읽기 모드 시험용 합성 글이라 뜻은 없습니다.`)).join('');
    if (i < n) body += '<w:p><w:r><w:br w:type="page"/></w:r></w:p>';
  }
  return zip({
    '[Content_Types].xml': `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`,
    '_rels/.rels': RELS('word/document.xml', 'officeDocument'),
    'word/document.xml': `${X}<w:document ${W}><w:body>${body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>`,
  });
}

/** 공유 문자열의 주민번호, 숫자 칸의 13자리 주민번호, 계좌 inlineStr 칸. */
export function piiXlsx() {
  const S = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"';
  return zip({
    '[Content_Types].xml': `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/></Types>`,
    '_rels/.rels': RELS('xl/workbook.xml', 'officeDocument'),
    'xl/workbook.xml': `${X}<workbook ${S} xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="명단" sheetId="1" r:id="rId1"/></sheets></workbook>`,
    'xl/_rels/workbook.xml.rels': `${X}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>`,
    'xl/sharedStrings.xml': `${X}<sst ${S} count="2" uniqueCount="2"><si><t>이름</t></si><si><r><t>900101-</t></r><r><t>1234568</t></r></si></sst>`,
    'xl/worksheets/sheet1.xml': `${X}<worksheet ${S}><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2"><v>9001011234568</v></c><c r="B2" t="inlineStr"><is><t>신한 계좌 110-123-456789</t></is></c><c r="C2"><v>42</v></c></row></sheetData></worksheet>`,
  });
}

/** 슬라이드 글상자의 주민번호(쪼개진 run)와 발표자 노트의 여권번호. */
export function piiPptx() {
  const A = 'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"';
  return zip({
    '[Content_Types].xml': `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>`,
    'ppt/slides/slide1.xml': `${X}<p:sld ${A}><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>주민번호 9001</a:t></a:r><a:r><a:t>01-1234568</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>`,
    'ppt/notesSlides/notesSlide1.xml': `${X}<p:notes ${A}><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>여권 M12345678 확인</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>`,
  });
}

/** 수식 칸 C1(=A1*3, 캐시 30)과 그에 기대는 D1(=C1+1, 캐시 31). xlsx 고치기 되돌리기 시험용. */
export function formulaXlsx() {
  const S = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"';
  return zip({
    '[Content_Types].xml': `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>`,
    '_rels/.rels': RELS('xl/workbook.xml', 'officeDocument'),
    'xl/workbook.xml': `${X}<workbook ${S} xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="계산" sheetId="1" r:id="rId1"/></sheets></workbook>`,
    'xl/_rels/workbook.xml.rels': `${X}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>`,
    'xl/worksheets/sheet1.xml': `${X}<worksheet ${S}><sheetData><row r="1"><c r="A1"><v>10</v></c><c r="C1"><f>A1*3</f><v>30</v></c><c r="D1"><f>C1+1</f><v>31</v></c></row></sheetData></worksheet>`,
  });
}
