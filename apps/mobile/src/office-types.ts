// Office(DOCX·XLSX·PPTX) 보기 모듈이 공유하는 계약. office.ts가 형식별 모듈을 동적 import()로 불러
// open()을 부른다. 형식별 모듈은 root(#pages)에 .page(data-page=i)를 바로 붙이고, 화면 폭에 맞춘
// 배율을 root.dataset.scale에 적는다(relayout()에서도 다시 적는다). 찾기 사각형은 배율 1의 쪽 CSS px다.

export type OfficeUi = {
  loadStep(n: number, to: number, ms: number, pages?: number): Promise<void>;
  toast(msg: string): void;
  cssScale(): number;
};

import type { ReadSource } from './reader-model';

export type OfficeDoc = {
  pages: number;
  search(q: string): { page: number; rects: { x: number; y: number; w: number; h: number }[] }[];
  printPages(): Promise<HTMLElement[]>;
  relayout(): void;
  close(): void;
  edit?: OfficeEdit;
  /** 읽기 모드용 소스. 읽기 모드를 지원하는 형식만(DOCX). 그림 주소는 makeUrl로 만들고 소스가 거둔다. */
  read?(makeUrl: (mime: string, data: Uint8Array) => string): ReadSource | null;
};

/** 고칠 수 있는 글자 자리 하나. id는 모듈 안에서만 뜻이 있다. rect는 배율 1의 쪽 CSS px. */
export type OfficeSpot = { id: string; text: string; rect: { x: number; y: number; w: number; h: number }; hint?: string | null; multiline?: boolean };
export type OfficeEdit = {
  /** 쪽 위의 점(배율 1 CSS px)에 있는 고칠 수 있는 자리. 없으면 null. 빈 표 칸·빈 문단·빈 셀도 자리다. */
  hit(page: number, x: number, y: number): OfficeSpot | null;
  /** 자리의 글자를 바꾸고 그 부분만 다시 그린다. 서식은 그 자리의 첫 글자 서식을 따른다. */
  setText(id: string, text: string): void;
  /** 되돌리기용(선택): 되돌려 놓을 글자를 받아, 글자 바꾸기 이상의 것(수식 되살리기 등)이 있으면 그렇게 한다. 없으면 setText. */
  undoText?(id: string, text: string): void;
  /** 모두 바꾸기. 바꾼 개수. */
  replaceAll(q: string, r: string): number;
  /** 원래 형식의 바이트. 원본 ZIP의 손대지 않은 파트는 바이트 그대로 둔다. */
  save(): Promise<Uint8Array>;
};
