// 오픈소스 고지. 라이선스 본문은 패키지에 든 원문을 그대로 읽어 온다(빌드 때 문자열로 묶임).
// 이 모듈은 고지 화면을 열 때만 불러온다.
import rhwp from '../node_modules/@rhwp/core/LICENSE?raw';
import rhwpThirdParty from '../node_modules/@rhwp/core/notices/THIRD_PARTY_LICENSES.md?raw';
import pdfjs from '../node_modules/pdfjs-dist/LICENSE?raw';
import pdfLib from '../node_modules/pdf-lib/LICENSE.md?raw';
import pdfLibParts from './notices/pdf-lib-licenses.md?raw';
import cantooPdfLib from '../node_modules/@cantoo/pdf-lib/LICENSE.md?raw';
import cantooParts from './notices/cantoo-pdf-lib-licenses.md?raw';
import docxPreview from '../node_modules/docx-preview/LICENSE?raw';
import docxParts from './notices/docx-preview-licenses.md?raw';
import sheetjs from '../node_modules/xlsx/LICENSE?raw';
import formulaParser from '../node_modules/fast-formula-parser/LICENSE?raw';
import formulaParts from './notices/formula-licenses.md?raw';
import noto from '../node_modules/@fontsource/noto-sans-kr/LICENSE?raw';
import tauriMit from '../node_modules/@tauri-apps/api/LICENSE-MIT?raw';
import openerSpdx from '../node_modules/@tauri-apps/plugin-opener/LICENSE.spdx?raw';
import pretendard from './fonts/Pretendard-LICENSE.txt?raw';
import nanumMyeongjo from './fonts/nanum-myeongjo-LICENSE.txt?raw';
import nanumBrush from './fonts/nanum-brush-script-LICENSE.txt?raw';
import songMyung from './fonts/song-myung-LICENSE.txt?raw';
import rustCrates from './notices/rust-licenses.md?raw';
import uvdocNotice from './notices/uvdoc-license.md?raw';
import playReview from './notices/play-review.md?raw';
import playUpdate from './notices/play-update.md?raw';
import cameraX from './notices/camerax.md?raw';
import dwPptxParts from './notices/dw-pptx-licenses.md?raw';
import { t } from './i18n.ts';

export type License = { name: string; what: string; license: string; url: string; text: string };

export const LICENSES: License[] = [
  { name: 'rhwp', what: t("문서를 읽고 그리고 저장하는 엔진"), license: 'MIT', url: 'https://github.com/edwardkim/rhwp', text: rhwp },
  { name: t("rhwp에 포함된 구성요소"), what: t("엔진이 쓰는 Rust 크레이트와 자료"), license: t("여러 라이선스"), url: 'https://github.com/edwardkim/rhwp', text: rhwpThirdParty },
  { name: 'PDF.js', what: t("PDF를 읽고 그리는 엔진"), license: 'Apache-2.0', url: 'https://github.com/mozilla/pdf.js', text: pdfjs },
  { name: 'pdf-lib', what: t("PDF에 양식 값과 서명을 기록하는 엔진"), license: 'MIT', url: 'https://github.com/Hopding/pdf-lib', text: pdfLib },
  { name: t("pdf-lib에 포함된 구성요소"), what: t("글꼴 처리(fontkit)·압축·PNG 읽기"), license: 'MIT · 0BSD', url: 'https://github.com/Hopding/fontkit', text: pdfLibParts },
  { name: '@cantoo/pdf-lib', what: t("암호가 걸린 PDF를 풀고 다시 잠그는 엔진(pdf-lib 포크)"), license: 'MIT', url: 'https://github.com/cantoo-scribe/pdf-lib', text: `${cantooPdfLib}\n\n${cantooParts}` },
  { name: t("PPTX 엔진 구성요소(Rust)"), what: t("PPTX 엔진(WebAssembly)에 묶인 압축·바인딩 크레이트와 도형 표 출처"), license: 'MIT · Apache-2.0 · Zlib · 0BSD', url: 'https://crates.io', text: dwPptxParts },
  { name: 'docx-preview', what: t("Word(DOCX) 문서를 읽고 그리는 엔진"), license: 'Apache-2.0', url: 'https://github.com/VolodymyrBaydalka/docxjs', text: docxPreview },
  { name: t("docx-preview에 포함된 구성요소"), what: t("ZIP 읽기(JSZip)·압축 풀기"), license: 'MIT', url: 'https://github.com/Stuk/jszip', text: docxParts },
  { name: 'SheetJS Community Edition', what: t("Excel(XLSX·옛 XLS) 통합 문서를 읽고, 옛 Word·PowerPoint(DOC·PPT) 파일 묶음(CFB)을 푸는 엔진"), license: 'Apache-2.0', url: 'https://sheetjs.com', text: sheetjs },
  { name: 'fast-formula-parser', what: t("Excel(XLSX) 칸을 고친 뒤 수식을 다시 계산하는 엔진"), license: 'MIT', url: 'https://github.com/LesterLyu/fast-formula-parser', text: formulaParser },
  { name: t("fast-formula-parser에 포함된 구성요소"), what: t("수식 문법 해석(chevrotain)·통계·특수 함수"), license: 'Apache-2.0 · MIT', url: 'https://github.com/chevrotain/chevrotain', text: formulaParts },
  { name: 'Tauri', what: t("앱 틀"), license: t("MIT 또는 Apache-2.0"), url: 'https://tauri.app', text: `${tauriMit}\n\n${t("바깥 앱으로 열기(opener 플러그인, 웹사이트·문의)")}:\n${openerSpdx}` },
  { name: t("UVDoc (정밀 펴기 모델)"), what: t("휜 종이를 펴는 모형"), license: 'MIT', url: 'https://github.com/tanguymagne/UVDoc', text: uvdocNotice },
  { name: 'CameraX', what: t("Android에서 종이를 찍는 카메라 화면"), license: 'Apache-2.0', url: 'https://developer.android.com/jetpack/androidx/releases/camera', text: cameraX },
  { name: t("Google Play 인앱 리뷰"), what: t("Android에서 스토어 별점 창 띄우기"), license: t("Play Core SDK 이용약관"), url: 'https://developer.android.com/guide/playcore/license', text: playReview },
  { name: t("Google Play 앱 내 업데이트"), what: t("Android에서 새 버전 받기"), license: t("Play Core SDK 이용약관"), url: 'https://developer.android.com/guide/playcore/license', text: playUpdate },
  { name: t("앱의 Rust 구성요소"), what: t("Tauri와 함께 앱에 들어간 크레이트"), license: t("여러 라이선스"), url: 'https://crates.io', text: rustCrates },
  { name: 'Pretendard', what: t("앱 화면 글꼴"), license: 'SIL OFL 1.1', url: 'https://github.com/orioncactus/pretendard', text: pretendard },
  { name: 'Noto Sans KR · Noto Sans JP · Noto Sans SC · Noto Sans TC · Noto Serif KR', what: t("문서 대체 글꼴 · PDF 양식 글자"), license: 'SIL OFL 1.1', url: 'https://fonts.google.com/noto', text: noto },
  { name: t("나눔명조 · 나눔 붓글씨 · 송명"), what: t("도장 글꼴"), license: 'SIL OFL 1.1', url: 'https://github.com/fontsource/font-files', text: [nanumMyeongjo, nanumBrush, songMyung].join('\n\n----------\n\n') },
];
