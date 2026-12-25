// 홈 화면의 종이(문서 첫 쪽) 자리 표시. 실제 첫 쪽 그림이 아직 없을 때와 처음 켠 화면의 종이 더미에 쓴다.
// 안에 사용자 글이 들어가지 않는 고정 마크업이다.
import { t } from './i18n';
import { svg } from './icons';
import { formatOf, isLandscape } from './home-model';

const LN = (cls = '', style = ''): string => `<div class="ln ${cls}"${style ? ` style="${style}"` : ''}></div>`;

function sheet(): string {
  const cells: string[] = [];
  for (let r = 0; r < 10; r++) {
    for (let c = 0; c < 6; c++) {
      if (r === 0) cells.push('<b class="hd"></b>');
      else if (c === 0) cells.push('<b class="hd"></b>');
      else if (r === 1) cells.push('<b class="th"></b>');
      else if (r <= 7 && c >= 2) cells.push('<b class="n"></b>');
      else cells.push('<b></b>');
    }
  }
  return `<div class="sheet">${cells.join('')}</div>`;
}

const TABLE =
  '<div class="mini-tbl"><b class="h"></b><b class="h"></b><b class="h"></b><b></b><b></b><b></b></div>';

/** 형식 묶음별 첫 쪽 자리 표시의 안쪽 마크업. */
function inner(kind: string): string {
  switch (formatOf(kind)) {
    case 'hwp':
      return `<div class="pg">${LN('t')}${LN('c')}${LN('h', 'margin-top:8%')}${LN('m')}${LN()}${TABLE}${LN('s')}</div>`;
    case 'docx':
      return `<div class="pg">${LN('h')}${LN('m')}${LN()}${LN('m')}${LN('s')}${LN('h', 'margin-top:6%')}${LN()}${LN('m')}</div>`;
    case 'xlsx':
      return sheet();
    case 'pptx':
      return `<div class="slide"><div class="bar"></div><div class="row"><div class="txt">${LN()}${LN('m')}${LN('s')}</div><div class="col" style="height:45%"></div><div class="col" style="height:70%"></div><div class="col" style="height:95%"></div></div></div>`;
    case 'pdf':
      return `<div class="pg">${LN('t')}${LN('m', 'margin-top:8%')}${LN()}${LN('m')}${LN('s')}${LN()}</div><span class="stamp"></span>`;
    default:
      return `<div class="pg">${LN('h')}${LN('m')}${LN()}${LN('s')}</div>`;
  }
}

/** `<div class="paper">`: 왼쪽 형식 색 띠 + 자리 표시. 가로 형식(슬라이드)은 `land`. */
export function paperEl(kind: string): HTMLElement {
  const paper = document.createElement('div');
  paper.className = `paper${isLandscape(kind) ? ' land' : ''}`;
  const edge = document.createElement('span');
  edge.className = `edge e-${formatOf(kind) ?? 'none'}`;
  paper.innerHTML = inner(kind);
  paper.prepend(edge);
  return paper;
}

/** 실제 첫 쪽 그림을 종이에 얹는다(자리 표시 안쪽을 걷어 내고 그림으로 바꾼다). */
export function showImage(paper: HTMLElement, url: string): void {
  const edge = paper.querySelector('.edge');
  const img = document.createElement('img');
  img.className = 'page-img';
  img.alt = '';
  img.draggable = false;
  img.src = url;
  paper.classList.add('has-img');
  paper.replaceChildren(...(edge ? [edge] : []), img);
}

/** 그림이 비어 있으면(url '') 암호 문서다: 첫 쪽 대신 자물쇠. */
export function showThumb(paper: HTMLElement, url: string): void {
  if (url) return showImage(paper, url);
  const edge = paper.querySelector('.edge');
  const lock = document.createElement('div');
  lock.className = 'page-lock';
  lock.innerHTML = svg('lock');
  lock.append(t('암호 문서'));
  // has-img는 종이를 그림 크기에 맞춘다. 자물쇠는 빈 종이 크기 그대로 둔다.
  paper.replaceChildren(...(edge ? [edge] : []), lock);
}
