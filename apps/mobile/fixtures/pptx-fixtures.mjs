// 합성 PPTX 시험 덱 생성기(실제 서류 아님).
// 모든 내용은 이 파일이 시험 안에서 만든다. 저장소에는 덱 파일을 두지 않는다.
//   사용: node apps/mobile/fixtures/pptx-fixtures.mjs <출력폴더>   → <이름>.pptx 와 manifest.json
//   코드: import { pptxFixtures } from './pptx-fixtures.mjs'; // { 이름: Uint8Array }
// 기준선(PNG·PDF·시간)은 저장소 밖(~/.cache/doorwest-pptx-baseline/)에 둔다.
import { createRequire } from 'node:module';
import { crc32, deflateSync } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const { zipSync, strToU8 } = require(join(dirname(fileURLToPath(import.meta.url)), '../node_modules/fflate'));

const X = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n';
const NS_A = 'http://schemas.openxmlformats.org/drawingml/2006/main';
const NS_P = 'http://schemas.openxmlformats.org/presentationml/2006/main';
const NS_R = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
const NS_C = 'http://schemas.openxmlformats.org/drawingml/2006/chart';
const REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships/';
const NSDECL = `xmlns:a="${NS_A}" xmlns:r="${NS_R}" xmlns:p="${NS_P}"`;
const W = 12192000; // 13.333in
const H = 6858000; // 7.5in
const IN = 914400;
const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

// ── 그림(합성 PNG) ───────────────────────────────────────────────────────
function png(w, h, px) {
  const raw = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (w * 4 + 1)] = 0;
    for (let x = 0; x < w; x++) {
      const [r, g, b, a] = px(x, y);
      raw.set([r, g, b, a], y * (w * 4 + 1) + 1 + x * 4);
    }
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 6;
  return new Uint8Array(Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]));
}
/** 240x160: 가로 빨강·세로 초록 기울기 + 모서리 표시(자르기 확인용) + 검은 테두리 */
const photoPng = () => png(240, 160, (x, y) => {
  if (x < 3 || y < 3 || x >= 237 || y >= 157) return [0, 0, 0, 255];
  if (x < 40 && y < 40) return [255, 255, 255, 255];
  if (x >= 200 && y >= 120) return [0, 0, 0, 255];
  return [Math.round((x / 240) * 255), Math.round((y / 160) * 255), 160, 255];
});
/** 32x32 바둑판(바둑판 채움·배경 확인용) */
const tilePng = () => png(32, 32, (x, y) => (((x >> 3) + (y >> 3)) & 1 ? [30, 90, 160, 255] : [230, 240, 250, 255]));

// ── 도형·글자 조각 ──────────────────────────────────────────────────────
const solid = (c) => `<a:solidFill>${c.startsWith('#') ? `<a:srgbClr val="${c.slice(1)}"/>` : `<a:schemeClr val="${c}"/>`}</a:solidFill>`;
const lnx = (c = '#333333', w = 12700, extra = '') => `<a:ln w="${w}">${solid(c)}${extra}</a:ln>`;
const xf = ({ x, y, w, h, rot, flipH, flipV }, tag = 'a:xfrm') =>
  `<${tag}${rot ? ` rot="${Math.round(rot * 60000)}"` : ''}${flipH ? ' flipH="1"' : ''}${flipV ? ' flipV="1"' : ''}><a:off x="${Math.round(x)}" y="${Math.round(y)}"/><a:ext cx="${Math.round(w)}" cy="${Math.round(h)}"/></${tag}>`;
const prst = (name, av = '') => `<a:prstGeom prst="${name}"><a:avLst>${av}</a:avLst></a:prstGeom>`;

const run = (t, o = {}) =>
  `<a:r><a:rPr lang="${o.lang ?? 'ko-KR'}"${o.sz === null ? '' : ` sz="${o.sz ?? 1800}"`}${o.b ? ' b="1"' : ''}${o.i ? ' i="1"' : ''}${o.u ? ' u="sng"' : ''}${o.strike ? ' strike="sngStrike"' : ''}${o.spc ? ` spc="${o.spc}"` : ''}${o.baseline ? ` baseline="${o.baseline}"` : ''} dirty="0">${o.color ? solid(o.color) : ''}${o.hl ? `<a:highlight><a:srgbClr val="${o.hl}"/></a:highlight>` : ''}${o.font ? `<a:latin typeface="${o.font}"/><a:ea typeface="${o.font}"/>` : ''}</a:rPr><a:t>${esc(t)}</a:t></a:r>`;
const para = (runs, o = {}) => {
  const attrs = `${o.algn ? ` algn="${o.algn}"` : ''}${o.marL != null ? ` marL="${o.marL}"` : ''}${o.indent != null ? ` indent="${o.indent}"` : ''}${o.lvl ? ` lvl="${o.lvl}"` : ''}${o.rtl ? ' rtl="1"' : ''}`;
  const kids = `${o.lnSpc ? `<a:lnSpc><a:spcPct val="${o.lnSpc}"/></a:lnSpc>` : ''}${o.spcBef != null ? `<a:spcBef><a:spcPts val="${o.spcBef}"/></a:spcBef>` : ''}${o.spcAft != null ? `<a:spcAft><a:spcPts val="${o.spcAft}"/></a:spcAft>` : ''}${o.bu ?? ''}`;
  const body = typeof runs === 'string' && !runs.startsWith('<a:') ? run(runs, o.r) : runs;
  return `<a:p>${attrs || kids ? `<a:pPr${attrs}>${kids}</a:pPr>` : ''}${body}</a:p>`;
};
const bullet = (ch = '•') => `<a:buFont typeface="Arial"/><a:buChar char="${ch}"/>`;
const autonum = (t = 'arabicPeriod') => `<a:buFont typeface="+mj-lt"/><a:buAutoNum type="${t}"/>`;
const tx = (paras, body = '<a:bodyPr wrap="square" rtlCol="0"><a:noAutofit/></a:bodyPr>') => `<p:txBody>${body}<a:lstStyle/>${paras}</p:txBody>`;

let sid = 1; // 슬라이드마다 reset()
const nid = () => ++sid;
const sp = (o) => {
  const id = o.id ?? nid();
  const geom = o.geom ?? prst(o.prst ?? 'rect', o.av ?? '');
  const spPr = `${o.noXfrm ? '' : xf(o)}${o.noGeom ? '' : geom}${o.fill ?? ''}${o.ln ?? ''}`;
  return `<p:sp><p:nvSpPr><p:cNvPr id="${id}" name="${esc(o.name ?? `도형 ${id}`)}"/><p:cNvSpPr${o.txBox ? ' txBox="1"' : ''}/><p:nvPr>${o.ph ?? ''}</p:nvPr></p:nvSpPr><p:spPr>${spPr}</p:spPr>${o.body ?? ''}</p:sp>`;
};
const textBox = (x, y, w, h, paras, o = {}) => sp({ x, y, w, h, txBox: true, fill: '<a:noFill/>', body: tx(paras, o.bodyPr), name: o.name ?? '글상자', ...o.sp });
const cxn = (o) => `<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="${nid()}" name="연결선 ${sid}"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>${xf(o)}${prst(o.prst ?? 'straightConnector1', o.av ?? '')}${lnx(o.color ?? '#444444', o.w ?? 19050, o.ends ?? '<a:tailEnd type="triangle"/>')}</p:spPr></p:cxnSp>`;
const pic = (o) => `<p:pic><p:nvPicPr><p:cNvPr id="${nid()}" name="${esc(o.name ?? '그림')}" descr="합성 시험 그림"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="${o.rid}">${o.alpha ? `<a:alphaModFix amt="${o.alpha}"/>` : ''}</a:blip>${o.src ? `<a:srcRect l="${o.src[0]}" t="${o.src[1]}" r="${o.src[2]}" b="${o.src[3]}"/>` : ''}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>${xf(o)}${o.geom ?? prst(o.prst ?? 'rect')}${o.ln ?? ''}</p:spPr></p:pic>`;
const grp = (o, kids) => `<p:grpSp><p:nvGrpSpPr><p:cNvPr id="${nid()}" name="${esc(o.name ?? '그룹')}"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm${o.rot ? ` rot="${Math.round(o.rot * 60000)}"` : ''}${o.flipH ? ' flipH="1"' : ''}${o.flipV ? ' flipV="1"' : ''}><a:off x="${o.x}" y="${o.y}"/><a:ext cx="${o.w}" cy="${o.h}"/><a:chOff x="${o.cx ?? 0}" y="${o.cy ?? 0}"/><a:chExt cx="${o.cw ?? o.w}" cy="${o.ch ?? o.h}"/></a:xfrm></p:grpSpPr>${kids}</p:grpSp>`;
const title = (t, ph = '<p:ph type="title"/>') => sp({ ph, noXfrm: true, noGeom: true, name: '제목', body: tx(para(run(t, { sz: null })), '<a:bodyPr/>') });
const frame = (o, inner, uri) => `<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="${nid()}" name="${esc(o.name ?? '프레임')}"/><p:cNvGraphicFramePr>${uri.endsWith('table') ? '<a:graphicFrameLocks noGrp="1"/>' : ''}</p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>${xf(o, 'p:xfrm')}<a:graphic><a:graphicData uri="${uri}">${inner}</a:graphicData></a:graphic></p:graphicFrame>`;

// ── 덱 조립 ─────────────────────────────────────────────────────────────
let EA_FONT = '맑은 고딕'; // 동아시아 글꼴: 기본은 실제 덱에서 흔한 맑은 고딕. 기준선은 이 Mac에 있는 글꼴로 만든다(--font)
const THEME = (name = 'DW Synthetic') => `${X}<a:theme xmlns:a="${NS_A}" name="${name}"><a:themeElements><a:clrScheme name="DW"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F2A44"/></a:dk2><a:lt2><a:srgbClr val="EEF1F6"/></a:lt2><a:accent1><a:srgbClr val="2E6FD8"/></a:accent1><a:accent2><a:srgbClr val="E8743B"/></a:accent2><a:accent3><a:srgbClr val="3BA776"/></a:accent3><a:accent4><a:srgbClr val="9B59B6"/></a:accent4><a:accent5><a:srgbClr val="F2C230"/></a:accent5><a:accent6><a:srgbClr val="D6455D"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="DW"><a:majorFont><a:latin typeface="Arial"/><a:ea typeface="${EA_FONT}"/><a:cs typeface="Arial"/><a:font script="Hang" typeface="${EA_FONT}"/></a:majorFont><a:minorFont><a:latin typeface="Arial"/><a:ea typeface="${EA_FONT}"/><a:cs typeface="Arial"/><a:font script="Hang" typeface="${EA_FONT}"/></a:minorFont></a:fontScheme><a:fmtScheme name="DW"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="60000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:shade val="80000"/></a:schemeClr></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="95000"/></a:schemeClr></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:shade val="90000"/></a:schemeClr></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>`;

const lvl = (n, sz, extra = '') => `<a:lvl${n}pPr marL="${(n - 1) * 342900}" indent="-285750" algn="l"><a:lnSpc><a:spcPct val="100000"/></a:lnSpc><a:spcBef><a:spcPts val="${n === 1 ? 1000 : 400}"/></a:spcBef>${bullet()}<a:defRPr sz="${sz}" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl${n}pPr>`;
const ph = (id, name, phTag, x, y, w, h, body = '<a:p><a:endParaRPr lang="ko-KR"/></a:p>', bodyPr = '<a:bodyPr/>') => `<p:sp><p:nvSpPr><p:cNvPr id="${id}" name="${name}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr>${phTag}</p:nvPr></p:nvSpPr><p:spPr>${x == null ? '' : `${xf({ x, y, w, h })}${prst('rect')}`}</p:spPr><p:txBody>${bodyPr}<a:lstStyle/>${body}</p:txBody></p:sp>`;
const GRP0 = '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>';

const MASTER = `${X}<p:sldMaster ${NSDECL}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>${GRP0}${ph(2, '제목 개체 틀 1', '<p:ph type="title"/>', 609600, 365760, 10972800, 1000000, '<a:p><a:r><a:rPr lang="ko-KR"/><a:t>마스터 제목 스타일</a:t></a:r></a:p>', '<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0" anchor="ctr"><a:normAutofit/></a:bodyPr>')}${ph(3, '텍스트 개체 틀 2', '<p:ph type="body" idx="1"/>', 609600, 1500000, 10972800, 4400000, '<a:p><a:pPr lvl="0"/><a:r><a:rPr lang="ko-KR"/><a:t>마스터 본문 스타일</a:t></a:r></a:p>', '<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0"><a:normAutofit/></a:bodyPr>')}${ph(4, '날짜 개체 틀 3', '<p:ph type="dt" sz="half" idx="2"/>', 609600, 6356350, 2743200, 365125)}${ph(5, '바닥글 개체 틀 4', '<p:ph type="ftr" sz="quarter" idx="3"/>', 4038600, 6356350, 4114800, 365125)}${ph(6, '슬라이드 번호 개체 틀 5', '<p:ph type="sldNum" sz="quarter" idx="4"/>', 8839200, 6356350, 2743200, 365125, '<a:p><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="ko-KR"/><a:t>‹#›</a:t></a:fld><a:endParaRPr lang="ko-KR"/></a:p>')}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/><p:sldLayoutId id="2147483650" r:id="rId2"/><p:sldLayoutId id="2147483651" r:id="rId3"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr algn="l" defTabSz="914400"><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:buNone/><a:defRPr sz="3600" b="1" kern="1200"><a:solidFill><a:schemeClr val="tx2"/></a:solidFill><a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/><a:cs typeface="+mj-cs"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle>${lvl(1, 2400)}${lvl(2, 2000)}${lvl(3, 1800)}${lvl(4, 1600)}${lvl(5, 1600)}</p:bodyStyle><p:otherStyle><a:defPPr><a:defRPr lang="ko-KR"/></a:defPPr><a:lvl1pPr marL="0" algn="l" defTabSz="914400"><a:defRPr sz="1800" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>`;
const LAYOUT = (name, type, shapes) => `${X}<p:sldLayout ${NSDECL} type="${type}" preserve="1"><p:cSld name="${name}"><p:spTree>${GRP0}${shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>`;
const footers = `${ph(4, '날짜 개체 틀 3', '<p:ph type="dt" sz="half" idx="10"/>')}${ph(5, '바닥글 개체 틀 4', '<p:ph type="ftr" sz="quarter" idx="11"/>')}${ph(6, '슬라이드 번호 개체 틀 5', '<p:ph type="sldNum" sz="quarter" idx="12"/>', null, null, null, null, '<a:p><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="ko-KR"/><a:t>‹#›</a:t></a:fld><a:endParaRPr lang="ko-KR"/></a:p>')}`;
const LAYOUTS = [
  LAYOUT('제목 및 내용', 'obj', `${ph(2, '제목 1', '<p:ph type="title"/>')}${ph(3, '내용 개체 틀 2', '<p:ph idx="1"/>', null, null, null, null, '<a:p><a:pPr lvl="0"/><a:r><a:rPr lang="ko-KR"/><a:t>레이아웃 본문</a:t></a:r></a:p>')}${footers}`),
  LAYOUT('제목만', 'titleOnly', `${ph(2, '제목 1', '<p:ph type="title"/>', 609600, 200000, 10972800, 800000)}${footers}`),
  LAYOUT('빈 화면', 'blank', footers),
];

const CT = (parts, exts) => `${X}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>${exts.map(([e, t]) => `<Default Extension="${e}" ContentType="${t}"/>`).join('')}${parts.map(([p, t]) => `<Override PartName="/${p}" ContentType="${t}"/>`).join('')}</Types>`;
const RELS = (rels) => `${X}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${rels.map(([id, type, target, mode]) => `<Relationship Id="${id}" Type="${type.startsWith('http') ? type : REL + type}" Target="${target}"${mode ? ` TargetMode="${mode}"` : ''}/>`).join('')}</Relationships>`;
const CT_PML = 'application/vnd.openxmlformats-officedocument.presentationml.';

const TBLSTYLES = (extra = '') => `${X}<a:tblStyleLst xmlns:a="${NS_A}" def="{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}">${extra}</a:tblStyleLst>`;
const CUSTOM_TBL_STYLE = `<a:tblStyle styleId="{D3A1B2C4-0000-4000-8000-00D00E57E571}" styleName="DW 합성 표 스타일"><a:wholeTbl><a:tcTxStyle><a:fontRef idx="minor"><a:prstClr val="black"/></a:fontRef><a:schemeClr val="dk1"/></a:tcTxStyle><a:tcStyle><a:tcBdr><a:left><a:ln w="12700"><a:solidFill><a:srgbClr val="7F7F7F"/></a:solidFill></a:ln></a:left><a:right><a:ln w="12700"><a:solidFill><a:srgbClr val="7F7F7F"/></a:solidFill></a:ln></a:right><a:top><a:ln w="12700"><a:solidFill><a:srgbClr val="7F7F7F"/></a:solidFill></a:ln></a:top><a:bottom><a:ln w="12700"><a:solidFill><a:srgbClr val="7F7F7F"/></a:solidFill></a:ln></a:bottom><a:insideH><a:ln w="12700"><a:solidFill><a:srgbClr val="BFBFBF"/></a:solidFill></a:ln></a:insideH><a:insideV><a:ln w="12700"><a:solidFill><a:srgbClr val="BFBFBF"/></a:solidFill></a:ln></a:insideV></a:tcBdr><a:fill><a:solidFill><a:srgbClr val="FFF8E1"/></a:solidFill></a:fill></a:tcStyle></a:wholeTbl><a:band1H><a:tcStyle><a:tcBdr/><a:fill><a:solidFill><a:srgbClr val="FFE9A8"/></a:solidFill></a:fill></a:tcStyle></a:band1H><a:firstCol><a:tcTxStyle b="on"><a:fontRef idx="minor"><a:prstClr val="black"/></a:fontRef><a:schemeClr val="dk1"/></a:tcTxStyle><a:tcStyle><a:tcBdr/><a:fill><a:solidFill><a:srgbClr val="F5D27A"/></a:solidFill></a:fill></a:tcStyle></a:firstCol><a:firstRow><a:tcTxStyle b="on"><a:fontRef idx="minor"><a:prstClr val="black"/></a:fontRef><a:schemeClr val="lt1"/></a:tcTxStyle><a:tcStyle><a:tcBdr/><a:fill><a:solidFill><a:srgbClr val="8A5A00"/></a:solidFill></a:fill></a:tcStyle></a:firstRow></a:tblStyle>`;

/**
 * slides: [{ body, layout=1|2|3, bg?, media?: [[rid, name, bytes]], charts?: [[rid, chartXml]], ext? }]
 * opts: { size, tblStyles, extraParts: {path: string|bytes}, extraCT: [[path, type]], extraPresRels, prefixed }
 */
function buildDeck(slides, opts = {}) {
  const [cx, cy] = opts.size ?? [W, H];
  const files = {};
  const parts = [
    ['ppt/presentation.xml', `${CT_PML}presentation.main+xml`],
    ['ppt/slideMasters/slideMaster1.xml', `${CT_PML}slideMaster+xml`],
    ['ppt/theme/theme1.xml', 'application/vnd.openxmlformats-officedocument.theme+xml'],
    ['ppt/presProps.xml', `${CT_PML}presProps+xml`],
    ['ppt/viewProps.xml', `${CT_PML}viewProps+xml`],
    ['ppt/tableStyles.xml', `${CT_PML}tableStyles+xml`],
    ...LAYOUTS.map((_, i) => [`ppt/slideLayouts/slideLayout${i + 1}.xml`, `${CT_PML}slideLayout+xml`]),
    ...(opts.extraCT ?? []),
  ];
  const presRels = [['rId1', 'slideMaster', 'slideMasters/slideMaster1.xml'], ['rId2', 'theme', 'theme/theme1.xml'], ['rId3', 'presProps', 'presProps.xml'], ['rId4', 'viewProps', 'viewProps.xml'], ['rId5', 'tableStyles', 'tableStyles.xml'], ...(opts.extraPresRels ?? [])];
  const exts = new Map();
  slides.forEach((s, i) => {
    const n = i + 1;
    parts.push([`ppt/slides/slide${n}.xml`, `${CT_PML}slide+xml`]);
    presRels.push([`rId${100 + n}`, 'slide', `slides/slide${n}.xml`]);
    const rels = [['rId1', 'slideLayout', `../slideLayouts/slideLayout${s.layout ?? 1}.xml`]];
    for (const [rid, name, bytes] of s.media ?? []) {
      files[`ppt/media/${name}`] = bytes;
      exts.set('png', 'image/png');
      rels.push([rid, 'image', `../media/${name}`]);
    }
    for (const [rid, name, xml] of s.charts ?? []) {
      files[`ppt/charts/${name}.xml`] = xml;
      parts.push([`ppt/charts/${name}.xml`, 'application/vnd.openxmlformats-officedocument.drawingml.chart+xml']);
      rels.push([rid, 'chart', `../charts/${name}.xml`]);
    }
    for (const r of s.rels ?? []) rels.push(r);
    files[`ppt/slides/slide${n}.xml`] = `${X}<p:sld ${NSDECL}${s.nsExtra ?? ''}><p:cSld${s.name ? ` name="${esc(s.name)}"` : ''}>${s.bg ?? ''}<p:spTree>${GRP0}${s.body}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>${s.ext ?? ''}</p:sld>`;
    files[`ppt/slides/_rels/slide${n}.xml.rels`] = RELS(rels);
  });
  files['[Content_Types].xml'] = CT(parts, [...exts]);
  files['_rels/.rels'] = RELS([['rId1', 'officeDocument', 'ppt/presentation.xml'], ['rId2', 'http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties', 'docProps/core.xml'], ['rId3', 'extended-properties', 'docProps/app.xml']]);
  files['docProps/core.xml'] = `${X}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>도어웨스트 합성 시험 덱</dc:title><dc:creator>doorwest fixtures</dc:creator><dcterms:created xsi:type="dcterms:W3CDTF">2026-12-17T00:00:00Z</dcterms:created></cp:coreProperties>`;
  files['docProps/app.xml'] = `${X}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>doorwest-fixtures</Application><Slides>${slides.length}</Slides></Properties>`;
  files['[Content_Types].xml'] = files['[Content_Types].xml'].replace('</Types>', '<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>');
  files['ppt/presentation.xml'] = `${X}<p:presentation ${NSDECL} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>${slides.map((_, i) => `<p:sldId id="${256 + i}" r:id="rId${101 + i}"/>`).join('')}</p:sldIdLst><p:sldSz cx="${cx}" cy="${cy}"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle><a:defPPr><a:defRPr lang="ko-KR"/></a:defPPr><a:lvl1pPr marL="0" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:defRPr sz="1800" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr></p:defaultTextStyle></p:presentation>`;
  files['ppt/_rels/presentation.xml.rels'] = RELS(presRels);
  files['ppt/presProps.xml'] = `${X}<p:presentationPr ${NSDECL}/>`;
  files['ppt/viewProps.xml'] = `${X}<p:viewPr ${NSDECL}><p:normalViewPr><p:restoredLeft sz="15620"/><p:restoredTop sz="94660"/></p:normalViewPr></p:viewPr>`;
  files['ppt/tableStyles.xml'] = opts.tblStyles ?? TBLSTYLES();
  files['ppt/theme/theme1.xml'] = THEME();
  files['ppt/slideMasters/slideMaster1.xml'] = MASTER;
  files['ppt/slideMasters/_rels/slideMaster1.xml.rels'] = RELS([...LAYOUTS.map((_, i) => [`rId${i + 1}`, 'slideLayout', `../slideLayouts/slideLayout${i + 1}.xml`]), ['rId4', 'theme', '../theme/theme1.xml']]);
  LAYOUTS.forEach((x, i) => {
    files[`ppt/slideLayouts/slideLayout${i + 1}.xml`] = x;
    files[`ppt/slideLayouts/_rels/slideLayout${i + 1}.xml.rels`] = RELS([['rId1', 'slideMaster', '../slideMasters/slideMaster1.xml']]);
  });
  Object.assign(files, opts.extraParts ?? {});
  if (opts.extraCT) files['[Content_Types].xml'] = files['[Content_Types].xml']; // extraCT는 parts에 이미 들어 있다
  if (opts.prefixed) for (const k of Object.keys(files)) if (/^ppt\/(?!.*_rels).*\.xml$/.test(k) && typeof files[k] === 'string') files[k] = reprefix(files[k]);
  const order = ['[Content_Types].xml', '_rels/.rels', ...Object.keys(files).filter((k) => k !== '[Content_Types].xml' && k !== '_rels/.rels')];
  return zipSync(Object.fromEntries(order.map((k) => [k, typeof files[k] === 'string' ? strToU8(files[k]) : files[k]])));
}
/** a:·p:·r: 접두어를 다른 이름(d:·pr:·rel:)으로 바꾼다(접두어가 아니라 URI로 알아봐야 하는지 확인용). */
const reprefix = (s) => s
  .replace(/(<\/?)a:/g, '$1d:').replace(/(<\/?)p:/g, '$1pr:')
  .replace(/xmlns:a=/g, 'xmlns:d=').replace(/xmlns:p=/g, 'xmlns:pr=').replace(/xmlns:r=/g, 'xmlns:rel=')
  .replace(/ r:(id|embed|link)=/g, ' rel:$1=');

const begin = () => { sid = 1; };
const sl = (body, o = {}) => ({ body, ...o });
const ko = (n) => '가나다라마바사아자차카타파하'.repeat(Math.ceil(n / 14)).slice(0, n);

// ── 덱 정의 ─────────────────────────────────────────────────────────────
const decks = {};

decks['placeholders-inherit'] = () => {
  begin();
  const s1 = sl(`${title('자리표시자 상속: 제목과 본문')}${sp({ ph: '<p:ph idx="1"/>', noXfrm: true, noGeom: true, name: '내용', body: tx(para(run('첫째 수준 글머리', { sz: null })) + para(run('둘째 수준 글머리', { sz: null }), { lvl: 1 }) + para(run('셋째 수준 글머리', { sz: null }), { lvl: 2 }), '<a:bodyPr/>') })}${sp({ ph: '<p:ph type="sldNum" sz="quarter" idx="12"/>', noXfrm: true, noGeom: true, name: '번호', body: tx('<a:p><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="ko-KR"/><a:t>‹#›</a:t></a:fld><a:endParaRPr lang="ko-KR"/></a:p>', '<a:bodyPr/>') })}`);
  begin();
  const s2 = sl(`${title('제목만 레이아웃(자체 위치)')}${textBox(609600, 1500000, 6000000, 800000, para(run('이 줄은 자리표시자가 아닌 글상자입니다.', { sz: 2000 })))}`, { layout: 2 });
  begin();
  // 빈 자리표시자(그리지 않는다)와 위치를 덮어쓴 자리표시자
  const s3 = sl(`${sp({ ph: '<p:ph type="title"/>', x: 609600, y: 300000, w: 6000000, h: 700000, noGeom: true, name: '제목 덮어씀', body: tx(para(run('위치·크기를 슬라이드가 덮어씀', { sz: 2800, color: '#C0392B' })), '<a:bodyPr/>') })}${sp({ ph: '<p:ph idx="1"/>', noXfrm: true, noGeom: true, name: '빈 내용', body: tx('<a:p><a:endParaRPr lang="ko-KR"/></a:p>', '<a:bodyPr/>') })}`);
  return buildDeck([s1, s2, s3]);
};

decks['theme-colors'] = () => {
  begin();
  const swatches = [];
  const fx = (c, mod) => `<a:solidFill><a:schemeClr val="${c}">${mod}</a:schemeClr></a:solidFill>`;
  const mods = ['', '<a:lumMod val="75000"/>', '<a:lumMod val="50000"/>', '<a:lumMod val="60000"/><a:lumOff val="40000"/>', '<a:lumMod val="20000"/><a:lumOff val="80000"/>', '<a:tint val="40000"/>', '<a:shade val="50000"/>', '<a:alpha val="50000"/>', '<a:satMod val="150000"/>', '<a:hueOff val="3600000"/>'];
  ['accent1', 'accent2', 'accent3', 'accent4', 'accent5', 'accent6', 'dk2', 'lt2'].forEach((c, r) => mods.forEach((m, k) => {
    swatches.push(sp({ x: 400000 + k * 1100000, y: 500000 + r * 760000, w: 1000000, h: 680000, name: `${c} ${k}`, fill: fx(c, m), ln: lnx('#222222', 6350) }));
  }));
  const s1 = sl(`${swatches.join('')}${textBox(400000, 6600000, 11000000, 250000, para(run('행: accent1~6·dk2·lt2 / 열: 원색·lumMod 75·50·60+40·20+80·tint·shade·alpha·satMod·hueOff', { sz: 1000 })))}`, { layout: 3 });
  begin();
  const named = ['<a:srgbClr val="FF8000"/>', '<a:prstClr val="darkCyan"/>', '<a:hslClr hue="10800000" sat="70000" lum="40000"/>', '<a:sysClr val="windowText" lastClr="000000"/>', '<a:srgbClr val="336699"><a:alpha val="40000"/></a:srgbClr>'];
  const s2 = sl(`${named.map((c, i) => sp({ x: 500000 + i * 2300000, y: 800000, w: 2000000, h: 1500000, name: `색 ${i}`, fill: `<a:solidFill>${c}</a:solidFill>`, ln: lnx('#222222', 9525) })).join('')}${textBox(500000, 2600000, 11000000, 400000, para(run('srgb · prstClr · hslClr · sysClr · srgb+alpha', { sz: 1400 })))}`, { layout: 3 });
  return buildDeck([s1, s2]);
};

const PRESETS = `line lineInv triangle rtTriangle rect diamond parallelogram trapezoid nonIsoscelesTrapezoid pentagon hexagon heptagon octagon decagon dodecagon star4 star5 star6 star7 star8 star10 star12 star16 star24 star32 roundRect round1Rect round2SameRect round2DiagRect snipRoundRect snip1Rect snip2SameRect snip2DiagRect plaque ellipse teardrop homePlate chevron pieWedge pie blockArc donut noSmoking rightArrow leftArrow upArrow downArrow stripedRightArrow notchedRightArrow bentUpArrow leftRightArrow upDownArrow leftUpArrow leftRightUpArrow quadArrow leftArrowCallout rightArrowCallout upArrowCallout downArrowCallout leftRightArrowCallout upDownArrowCallout quadArrowCallout bentArrow uturnArrow circularArrow leftCircularArrow leftRightCircularArrow curvedRightArrow curvedLeftArrow curvedUpArrow curvedDownArrow swooshArrow cube can lightningBolt heart sun moon smileyFace irregularSeal1 irregularSeal2 foldedCorner bevel frame halfFrame corner diagStripe chord arc leftBracket rightBracket leftBrace rightBrace bracketPair bracePair straightConnector1 bentConnector2 bentConnector3 bentConnector4 bentConnector5 curvedConnector2 curvedConnector3 curvedConnector4 curvedConnector5 callout1 callout2 callout3 accentCallout1 accentCallout2 accentCallout3 borderCallout1 borderCallout2 borderCallout3 accentBorderCallout1 accentBorderCallout2 accentBorderCallout3 wedgeRectCallout wedgeRoundRectCallout wedgeEllipseCallout cloudCallout cloud ribbon ribbon2 ellipseRibbon ellipseRibbon2 leftRightRibbon verticalScroll horizontalScroll wave doubleWave plus flowChartProcess flowChartAlternateProcess flowChartDecision flowChartInputOutput flowChartPredefinedProcess flowChartInternalStorage flowChartDocument flowChartMultidocument flowChartTerminator flowChartPreparation flowChartManualInput flowChartManualOperation flowChartConnector flowChartOffpageConnector flowChartPunchedCard flowChartPunchedTape flowChartSummingJunction flowChartOr flowChartCollate flowChartSort flowChartExtract flowChartMerge flowChartOnlineStorage flowChartOfflineStorage flowChartDelay flowChartMagneticTape flowChartMagneticDisk flowChartMagneticDrum flowChartDisplay actionButtonBlank actionButtonHome actionButtonHelp actionButtonInformation actionButtonForwardNext actionButtonBackPrevious actionButtonEnd actionButtonBeginning actionButtonReturn actionButtonDocument actionButtonSound actionButtonMovie gear6 gear9 funnel mathPlus mathMinus mathMultiply mathDivide mathEqual mathNotEqual cornerTabs squareTabs plaqueTabs chartX chartStar chartPlus`.split(/\s+/);
export const PRESET_NAMES = PRESETS;

decks['shapes-grid'] = () => {
  begin();
  const cols = 17;
  const rows = Math.ceil(PRESETS.length / cols);
  const cw = Math.floor(W / cols);
  const ch = Math.floor(H / rows);
  const out = PRESETS.map((name, i) => {
    const x = (i % cols) * cw + 60000;
    const y = Math.floor(i / cols) * ch + 40000;
    return sp({ x, y, w: cw - 160000, h: ch - 300000, prst: name, name, fill: solid('accent1'), ln: lnx('#1F2A44', 9525) })
      + textBox(x - 30000, y + ch - 290000, cw - 100000, 200000, para(run(name, { sz: 500, lang: 'en-US' }), { algn: 'ctr' }), { bodyPr: '<a:bodyPr wrap="none" lIns="0" tIns="0" rIns="0" bIns="0"><a:noAutofit/></a:bodyPr>', name: `라벨 ${name}` });
  });
  return buildDeck([sl(out.join(''), { layout: 3 })]);
};

decks['custgeom-connectors'] = () => {
  begin();
  const cg = (path) => `<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst>${path}</a:pathLst></a:custGeom>`;
  const star = '<a:path w="100" h="100"><a:moveTo><a:pt x="50" y="0"/></a:moveTo><a:lnTo><a:pt x="62" y="38"/></a:lnTo><a:lnTo><a:pt x="100" y="38"/></a:lnTo><a:lnTo><a:pt x="69" y="60"/></a:lnTo><a:lnTo><a:pt x="81" y="100"/></a:lnTo><a:lnTo><a:pt x="50" y="76"/></a:lnTo><a:lnTo><a:pt x="19" y="100"/></a:lnTo><a:lnTo><a:pt x="31" y="60"/></a:lnTo><a:lnTo><a:pt x="0" y="38"/></a:lnTo><a:lnTo><a:pt x="38" y="38"/></a:lnTo><a:close/></a:path>';
  const bez = '<a:path w="100" h="100"><a:moveTo><a:pt x="0" y="80"/></a:moveTo><a:cubicBezTo><a:pt x="20" y="-20"/><a:pt x="80" y="120"/><a:pt x="100" y="20"/></a:cubicBezTo><a:quadBezTo><a:pt x="60" y="0"/><a:pt x="40" y="40"/></a:quadBezTo><a:close/></a:path>';
  const arc = '<a:path w="100" h="100"><a:moveTo><a:pt x="0" y="50"/></a:moveTo><a:arcTo wR="50" hR="50" stAng="10800000" swAng="10800000"/><a:lnTo><a:pt x="50" y="100"/></a:lnTo><a:close/></a:path>';
  const twoPaths = '<a:path w="100" h="100" stroke="0"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="0"/></a:lnTo><a:lnTo><a:pt x="100" y="100"/></a:lnTo><a:lnTo><a:pt x="0" y="100"/></a:lnTo><a:close/></a:path><a:path w="100" h="100" fill="none"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="100"/></a:lnTo></a:path>';
  const shapes = [star, bez, arc, twoPaths].map((p, i) => sp({ x: 500000 + i * 2900000, y: 500000, w: 2400000, h: 2000000, geom: cg(p), name: `custGeom ${i}`, fill: solid(['accent1', 'accent3', 'accent2', 'accent4'][i]), ln: lnx('#222222', 19050) })).join('');
  const lines = ['straightConnector1', 'bentConnector2', 'bentConnector3', 'bentConnector4', 'curvedConnector2', 'curvedConnector3', 'curvedConnector4']
    .map((n, i) => cxn({ x: 500000 + (i % 4) * 2900000, y: 3200000 + Math.floor(i / 4) * 1500000, w: 2200000, h: 1000000, prst: n, ends: '<a:headEnd type="oval"/><a:tailEnd type="triangle"/>' })).join('');
  const dashes = ['dash', 'sysDot', 'lgDash', 'dashDot', 'lgDashDotDot'].map((d, i) => cxn({ x: 500000, y: 6000000 + i * 150000, w: 5000000, h: 0, prst: 'line', color: '#C0392B', ends: `<a:prstDash val="${d}"/><a:round/><a:tailEnd type="arrow"/>` })).join('').replace(/<a:ln w="19050">/g, '<a:ln w="28575" cap="rnd">');
  return buildDeck([sl(shapes + lines + dashes, { layout: 3 })]);
};

decks['group-rotate-flip'] = () => {
  begin();
  const rect = (x, y, w, h, c, t) => sp({ x, y, w, h, fill: solid(c), ln: lnx('#222222', 12700), body: tx(para(run(t, { sz: 1200, color: '#FFFFFF' }), { algn: 'ctr' }), '<a:bodyPr anchor="ctr"/>'), name: t });
  const s1 = sl(`${[0, 30, 90, 180, 270, 315].map((r, i) => sp({ x: 600000 + i * 1900000, y: 700000, w: 1400000, h: 800000, rot: r, flipH: false, fill: solid('accent1'), prst: 'rightArrow', ln: lnx('#222222'), name: `회전 ${r}`, body: tx(para(run(`${r}°`, { sz: 1400, color: '#FFFFFF' }), { algn: 'ctr' }), '<a:bodyPr anchor="ctr"/>') })).join('')}${[[1, 0], [0, 1], [1, 1]].map(([fh, fv], i) => sp({ x: 600000 + i * 3000000, y: 2300000, w: 2000000, h: 1000000, flipH: !!fh, flipV: !!fv, prst: 'rightArrow', fill: solid('accent2'), ln: lnx('#222222'), name: `뒤집기 ${fh}${fv}`, body: tx(para(run(`flipH${fh} flipV${fv} 글자`, { sz: 1400, color: '#FFFFFF' }), { algn: 'ctr' }), '<a:bodyPr anchor="ctr"/>') })).join('')}${sp({ x: 9000000, y: 2200000, w: 2400000, h: 1200000, rot: 20, flipH: true, flipV: true, prst: 'wedgeRectCallout', fill: solid('accent3'), ln: lnx('#222222'), name: '회전+양쪽 뒤집기', body: tx(para(run('회전20 + 뒤집기', { sz: 1400, color: '#FFFFFF' }), { algn: 'ctr' }), '<a:bodyPr anchor="ctr"/>') })}`, { layout: 3 });
  begin();
  // 그룹: 자식 좌표계(chOff/chExt)가 다른 그룹, 회전 그룹, 중첩 그룹, 뒤집힌 그룹
  const inner = (c) => rect(0, 0, 1000, 600, 'accent1', `A${c}`) + rect(1000, 600, 1000, 600, 'accent2', `B${c}`) + rect(0, 600, 1000, 600, 'accent3', `C${c}`);
  const g1 = grp({ x: 600000, y: 600000, w: 3000000, h: 1800000, cw: 2000, ch: 1200, name: '그룹 스케일(2000x1200→3000000x1800000)' }, inner(1));
  const g2 = grp({ x: 4300000, y: 600000, w: 3000000, h: 1800000, cw: 2000, ch: 1200, rot: 30, name: '회전 그룹' }, inner(2));
  const g3 = grp({ x: 8000000, y: 600000, w: 3000000, h: 1800000, cw: 2000, ch: 1200, flipH: true, name: '좌우 뒤집힌 그룹' }, inner(3));
  const nested = grp({ x: 1000000, y: 3300000, w: 4000000, h: 2400000, cw: 4000, ch: 2400, rot: 345, name: '바깥 그룹' }, grp({ x: 500, y: 300, w: 2000, h: 1200, cw: 2000, ch: 1200, rot: 40, name: '안쪽 그룹' }, inner(4)) + rect(2600, 200, 1200, 800, 'accent4', '바깥 자식'));
  const g5 = grp({ x: 7000000, y: 3500000, w: 3600000, h: 2000000, cx: 5000, cy: 5000, cw: 3000, ch: 1500, name: 'chOff 있는 그룹' }, rect(5000, 5000, 1500, 750, 'accent5', 'chOff 자식1') + rect(6500, 5750, 1500, 750, 'accent6', 'chOff 자식2'));
  return buildDeck([s1, sl(g1 + g2 + g3 + nested + g5, { layout: 3 })]);
};

decks['images-crop'] = () => {
  begin();
  const media = [['rId2', 'photo.png', photoPng()], ['rId3', 'tile.png', tilePng()]];
  const body = `${pic({ rid: 'rId2', x: 500000, y: 500000, w: 2400000, h: 1600000, name: '원본' })}${pic({ rid: 'rId2', x: 3200000, y: 500000, w: 2400000, h: 1600000, src: [25000, 25000, 25000, 25000], name: '자르기 25%' })}${pic({ rid: 'rId2', x: 5900000, y: 500000, w: 2400000, h: 1600000, src: [-20000, -20000, -20000, -20000], name: '음수 자르기(안쪽 여백)' })}${pic({ rid: 'rId2', x: 8600000, y: 500000, w: 2400000, h: 1600000, prst: 'ellipse', name: '타원 오리기' })}${pic({ rid: 'rId2', x: 500000, y: 2600000, w: 2400000, h: 1600000, prst: 'roundRect', ln: lnx('#C0392B', 38100), name: '둥근 사각형+테두리' })}${pic({ rid: 'rId2', x: 3200000, y: 2600000, w: 2400000, h: 1600000, alpha: 40000, name: '투명도 40%' })}${pic({ rid: 'rId2', x: 5900000, y: 2600000, w: 2400000, h: 1600000, prst: 'star5', name: '별 오리기' })}${pic({ rid: 'rId2', x: 8600000, y: 2600000, w: 2400000, h: 1600000, rot: 15, flipH: true, name: '회전+뒤집기' })}${sp({ x: 500000, y: 4600000, w: 2400000, h: 1600000, fill: `<a:blipFill dpi="0" rotWithShape="1"><a:blip r:embed="rId3"/><a:tile tx="0" ty="0" sx="100000" sy="100000" flip="none" algn="tl"/></a:blipFill>`, ln: lnx('#222222'), name: '바둑판 채움' })}${sp({ x: 3200000, y: 4600000, w: 2400000, h: 1600000, fill: `<a:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>`, prst: 'ellipse', ln: lnx('#222222'), name: '그림 채움 늘이기' })}${sp({ x: 5900000, y: 4600000, w: 2400000, h: 1600000, fill: `<a:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect l="20000" t="10000" r="20000" b="10000"/></a:stretch></a:blipFill>`, ln: lnx('#222222'), name: '그림 채움 fillRect' })}`;
  return buildDeck([sl(body, { layout: 3, media })]);
};

decks['fills-bg'] = () => {
  begin();
  const grad = (stops, lin) => `<a:gradFill rotWithShape="1"><a:gsLst>${stops.map(([p, c]) => `<a:gs pos="${p}"><a:srgbClr val="${c}"/></a:gs>`).join('')}</a:gsLst>${lin}</a:gradFill>`;
  const s1 = sl(`${[
    ['선형 0°', grad([[0, 'FF0000'], [100000, '0000FF']], '<a:lin ang="0" scaled="0"/>')],
    ['선형 45°', grad([[0, 'FFD700'], [50000, 'FF4500'], [100000, '4B0082']], '<a:lin ang="2700000" scaled="0"/>')],
    ['선형 90°', grad([[0, 'FFFFFF'], [100000, '000000']], '<a:lin ang="5400000" scaled="0"/>')],
    ['원형', grad([[0, 'FFFFFF'], [100000, '2E6FD8']], '<a:path path="circle"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path>')],
    ['사각형 경로', grad([[0, 'FFFF00'], [100000, '008000']], '<a:path path="rect"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path>')],
    ['무늬 채움', '<a:pattFill prst="dkUpDiag"><a:fgClr><a:srgbClr val="2E6FD8"/></a:fgClr><a:bgClr><a:srgbClr val="FFFFFF"/></a:bgClr></a:pattFill>'],
    ['투명 단색', '<a:solidFill><a:srgbClr val="D6455D"><a:alpha val="40000"/></a:srgbClr></a:solidFill>'],
    ['채움 없음', '<a:noFill/>'],
  ].map(([n, f], i) => sp({ x: 500000 + (i % 4) * 2900000, y: 600000 + Math.floor(i / 4) * 2600000, w: 2500000, h: 2200000, fill: f, ln: lnx('#222222', 12700), name: n, body: tx(para(run(n, { sz: 1400 }), { algn: 'ctr' }), '<a:bodyPr anchor="ctr"/>') })).join('')}`, {
    layout: 3,
    bg: `<p:bg><p:bgPr>${grad([[0, 'EEF1F6'], [100000, 'C9D6EE']], '<a:lin ang="5400000" scaled="0"/>')}<a:effectLst/></p:bgPr></p:bg>`,
  });
  begin();
  const s2 = sl(textBox(600000, 600000, 8000000, 800000, para(run('그림 배경(바둑판)', { sz: 2800, b: true, color: '#1F2A44' }))), {
    layout: 3, media: [['rId2', 'tile.png', tilePng()]],
    bg: `<p:bg><p:bgPr><a:blipFill dpi="0" rotWithShape="1"><a:blip r:embed="rId2"/><a:tile tx="0" ty="0" sx="100000" sy="100000" flip="none" algn="tl"/></a:blipFill><a:effectLst/></p:bgPr></p:bg>`,
  });
  begin();
  const s3 = sl(textBox(600000, 600000, 8000000, 800000, para(run('단색 배경 + 어두운 글자 반전 확인', { sz: 2800, b: true, color: '#FFFFFF' }))), {
    layout: 3, bg: `<p:bg><p:bgPr><a:solidFill><a:srgbClr val="1F2A44"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>`,
  });
  return buildDeck([s1, s2, s3]);
};

decks['tables'] = () => {
  const cell = (t, o = {}) => {
    const attrs = `${o.gridSpan ? ` gridSpan="${o.gridSpan}"` : ''}${o.rowSpan ? ` rowSpan="${o.rowSpan}"` : ''}${o.hMerge ? ' hMerge="1"' : ''}${o.vMerge ? ' vMerge="1"' : ''}`;
    const pr = `<a:tcPr${o.marL != null ? ` marL="${o.marL}"` : ''}${o.anchor ? ` anchor="${o.anchor}"` : ''}>${o.lnB ?? ''}${o.fill ?? ''}</a:tcPr>`;
    return `<a:tc${attrs}><a:txBody><a:bodyPr/><a:lstStyle/>${t == null ? '<a:p><a:endParaRPr lang="ko-KR"/></a:p>' : String(t).split('\n').map((l) => para(run(l, { sz: o.sz ?? 1400, b: o.b, color: o.color }), { algn: o.algn })).join('')}</a:txBody>${pr}</a:tc>`;
  };
  const table = (o, cols, rows, styleId, flags = 'firstRow="1" bandRow="1"') => frame(o, `<a:tbl><a:tblPr ${flags}>${styleId ? `<a:tableStyleId>${styleId}</a:tableStyleId>` : ''}</a:tblPr><a:tblGrid>${cols.map((w) => `<a:gridCol w="${w}"/>`).join('')}</a:tblGrid>${rows.map(([h, cs]) => `<a:tr h="${h}">${cs.join('')}</a:tr>`).join('')}</a:tbl>`, 'http://schemas.openxmlformats.org/drawingml/2006/table');
  begin();
  const s1 = sl(`${title('표: 병합과 기본 스타일(중간 2 강조 1)')}${table({ x: 609600, y: 1500000, w: 10000000, h: 3000000, name: '병합 표' }, [2000000, 2000000, 2000000, 2000000, 2000000], [
    [500000, [cell('구분', { rowSpan: 2, anchor: 'ctr' }), cell('1분기', { gridSpan: 2, algn: 'ctr' }), cell(null, { hMerge: true }), cell('2분기', { gridSpan: 2, algn: 'ctr' }), cell(null, { hMerge: true })]],
    [500000, [cell(null, { vMerge: true }), cell('계획'), cell('실적'), cell('계획'), cell('실적')]],
    [500000, [cell('사과'), cell('120'), cell('118'), cell('130'), cell('141')]],
    [500000, [cell('배'), cell('80'), cell('75'), cell('90'), cell('92')]],
    [700000, [cell('합계 및 비고\n두 줄 칸', { gridSpan: 3 }), cell(null, { hMerge: true }), cell(null, { hMerge: true }), cell('맞춤: 가운데', { gridSpan: 2, algn: 'ctr', anchor: 'ctr' }), cell(null, { hMerge: true })]],
  ], '{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}')}`, { layout: 2 });
  begin();
  const s2 = sl(`${title('표: 파일에 정의된 스타일 + 칸 직접 서식')}${table({ x: 609600, y: 1500000, w: 9000000, h: 2400000, name: '정의된 스타일 표' }, [3000000, 3000000, 3000000], [
    [500000, [cell('이름', { b: true }), cell('수량'), cell('비고')]],
    [500000, [cell('가'), cell('1'), cell('띠 행 1')]],
    [500000, [cell('나'), cell('2'), cell('띠 행 2')]],
    [500000, [cell('다', { fill: solid('#D6455D'), color: '#FFFFFF' }), cell('3', { fill: `<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FFFFFF"/></a:gs><a:gs pos="100000"><a:srgbClr val="2E6FD8"/></a:gs></a:gsLst><a:lin ang="0" scaled="0"/></a:gradFill>` }), cell('직접 채움', { lnB: `<a:lnB w="38100"><a:solidFill><a:srgbClr val="C0392B"/></a:solidFill></a:lnB>`, marL: 400000 })]],
  ], '{D3A1B2C4-0000-4000-8000-00D00E57E571}', 'firstRow="1" firstCol="1" bandRow="1"')}`, { layout: 2 });
  begin();
  const s3 = sl(`${title('표: 스타일 없음·긴 글·큰 글자')}${table({ x: 609600, y: 1500000, w: 7000000, h: 2200000, name: '무스타일 표' }, [2500000, 4500000], [
    [600000, [cell('항목', { b: true }), cell('설명')]],
    [1000000, [cell('긴 문장 칸'), cell('이 칸에는 줄바꿈이 일어나야 하는 조금 긴 한국어 합성 문장이 들어 있어 칸 높이가 늘어나는지 확인합니다.', { sz: 1400 })]],
    [600000, [cell('큰 글자', { sz: 3200 }), cell('Large', { sz: 3200 })]],
  ], null, '')}`, { layout: 2 });
  return buildDeck([s1, s2, s3], { tblStyles: TBLSTYLES(CUSTOM_TBL_STYLE) });
};

decks['bullets-numbering'] = () => {
  begin();
  const items = (bu, n = 3) => Array.from({ length: n }, (_, i) => para(run(`항목 ${i + 1}`, { sz: 1800 }), { marL: 457200, indent: -342900, bu })).join('');
  const s = sl(`${title('글머리 기호와 자동 번호')}${textBox(609600, 1500000, 3400000, 2400000, items(bullet('•')) + items(bullet('■')) + items('<a:buNone/>', 1), { name: '문자 글머리' })}${textBox(4200000, 1500000, 3400000, 4000000, items(autonum('arabicPeriod')) + items(autonum('alphaLcParenR')) + items(autonum('romanUcPeriod')) + items(autonum('circleNumDbPlain'), 2) + items(`<a:buFont typeface="+mj-lt"/><a:buAutoNum type="arabicPeriod" startAt="5"/>`, 2), { name: '자동 번호' })}${textBox(7800000, 1500000, 3800000, 3200000, para(run('수준 0', { sz: 1800 }), { marL: 285750, indent: -285750, bu: bullet() }) + para(run('수준 1', { sz: 1600 }), { lvl: 1, marL: 742950, indent: -285750, bu: bullet('–') }) + para(run('수준 2', { sz: 1400 }), { lvl: 2, marL: 1200150, indent: -228600, bu: bullet('»') }) + para(run('색 글머리', { sz: 1800 }), { marL: 285750, indent: -285750, bu: `<a:buClr><a:srgbClr val="C0392B"/></a:buClr><a:buSzPct val="150000"/>${bullet('●')}` }), { name: '수준·색' })}`);
  return buildDeck([s]);
};

const LONG1 = '도어웨스트는 서버 없이 기기 안에서 문서를 열고 고치는 앱입니다. 이 문단은 합성 시험용으로 만든 글이며 실제 문서의 내용이 아닙니다. 어절 단위로 줄이 바뀌는지, 한 어절이 줄보다 길 때 음절에서 끊기는지, 쉼표와 마침표 같은 문장 부호가 줄 맨 앞에 오지 않는지 확인하려고 일부러 길게 썼습니다. 숫자 12,345.67과 영문 mixed English words, 괄호 (예시), 따옴표 “인용”이 함께 섞여 있습니다.';
decks['korean-text'] = () => {
  begin();
  const s1 = sl(`${title('한국어 긴 문단: 줄바꿈')}${textBox(609600, 1500000, 5200000, 4500000, para(run(LONG1, { sz: 1600 })), { name: '긴 문단 폭 5.2M' })}${textBox(6200000, 1500000, 2300000, 4500000, para(run(LONG1.slice(0, 120), { sz: 1600 })), { name: '좁은 상자' })}${textBox(8800000, 1500000, 2800000, 4500000, para(run(LONG1.slice(0, 120), { sz: 1600 }), { algn: 'just' }) + para(run('가운데 정렬 문단입니다. 두 줄이 되도록 조금 길게 씁니다.', { sz: 1600 }), { algn: 'ctr' }) + para(run('오른쪽 정렬 문단입니다. 두 줄이 되도록 조금 길게 씁니다.', { sz: 1600 }), { algn: 'r' }), { name: '정렬' })}`);
  begin();
  const s2 = sl(`${title('금칙·긴 어절·한 줄 가득')}${textBox(609600, 1500000, 2600000, 4000000, para(run('긴어절없는공백이없는아주긴한국어단어가상자폭보다길어서음절에서끊겨야합니다.', { sz: 1600 })) + para(run('averyveryveryveryverylongenglishwordwithoutanyspacesatall 끝', { sz: 1600, lang: 'en-US' })), { name: '긴 어절' })}${textBox(3500000, 1500000, 2600000, 4000000, para(run('문장 부호가 줄 맨 앞에 오면 안 됩니다, 마침표. 쉼표, 물음표? 느낌표! 닫는 괄호) 따옴표” 뒤에도 마찬가지입니다.', { sz: 1600 })), { name: '금칙 문자' })}${textBox(6400000, 1500000, 2600000, 4000000, para(run('(여는 괄호는 줄 끝에 남으면 안 됩니다) “여는 따옴표도 그렇습니다” 가나다라마바사아자차카타파하', { sz: 1600 })), { name: '줄 끝 금칙' })}${textBox(9300000, 1500000, 2400000, 4000000, para(run('줄 간격 150%', { sz: 1600 }) + run(' 이어지는 글자입니다. 문단 앞뒤 간격도 넣었습니다.', { sz: 1600 }), { lnSpc: 150000, spcBef: 600, spcAft: 600 }) + para(run('줄 간격 80% 이어지는 글자입니다. 문단 앞뒤 간격도 넣었습니다.', { sz: 1600 }), { lnSpc: 80000 }), { name: '줄 간격' })}`);
  begin();
  // 자동 맞춤: 파일에 저장된 fontScale·lnSpcReduction, 줄이기 없음(넘침), 상자 늘리기(spAutoFit)
  const long = LONG1 + LONG1;
  const box = (x, name, bodyPr) => sp({ x, y: 1500000, w: 3500000, h: 3500000, fill: solid('lt2'), ln: lnx('#1F2A44', 12700), name, body: tx(para(run(long, { sz: 1800 })), bodyPr) });
  const s3 = sl(`${title('자동 맞춤')}${box(609600, '줄이기 70%/간격 20%', '<a:bodyPr wrap="square"><a:normAutofit fontScale="70000" lnSpcReduction="20000"/></a:bodyPr>')}${box(4400000, '줄이기 없음(넘침)', '<a:bodyPr wrap="square"><a:noAutofit/></a:bodyPr>')}${sp({ x: 8200000, y: 1500000, w: 3500000, h: 800000, fill: solid('lt2'), ln: lnx('#1F2A44', 12700), name: '상자 늘리기 spAutoFit', body: tx(para(run(LONG1, { sz: 1400 })), '<a:bodyPr wrap="square"><a:spAutoFit/></a:bodyPr>') })}`);
  begin();
  // 서식 섞임: 굵게·기울임·밑줄·취소선·색·형광펜·자간·첨자·글꼴
  const s4 = sl(`${title('글자 서식')}${textBox(609600, 1500000, 10900000, 4400000,
    para(run('굵게 ', { sz: 2400, b: true }) + run('기울임 ', { sz: 2400, i: true }) + run('밑줄 ', { sz: 2400, u: true }) + run('취소선 ', { sz: 2400, strike: true }) + run('색상 ', { sz: 2400, color: '#C0392B' }) + run('형광펜', { sz: 2400, hl: 'FFFF00' }))
    + para(run('자간 넓게 ', { sz: 2400, spc: 600 }) + run('자간 좁게 ', { sz: 2400, spc: -150 }) + run('x', { sz: 2400, lang: 'en-US' }) + run('2', { sz: 2400, baseline: '30000', lang: 'en-US' }) + run(' H', { sz: 2400, lang: 'en-US' }) + run('2', { sz: 2400, baseline: '-25000', lang: 'en-US' }) + run('O', { sz: 2400, lang: 'en-US' }))
    + para(run('큰 글자 48pt', { sz: 4800 }) + run(' 작은 글자 10pt', { sz: 1000 }) + run(' 명조 계열', { sz: 2400, font: '바탕' }) + run(' Georgia serif', { sz: 2400, font: 'Georgia', lang: 'en-US' }))
    + para(run('أ', { sz: 2400, lang: 'ar-SA' }) + run('مرحبا بالعالم ', { sz: 2400, lang: 'ar-SA' }) + run('한국어와 섞임', { sz: 2400 }), { rtl: true, algn: 'r' }), { name: '서식 문단' })}`);
  return buildDeck([s1, s2, s3, s4]);
};

decks['vertical-text'] = () => {
  begin();
  const v = (x, vert, name) => sp({ x, y: 600000, w: 1800000, h: 5200000, fill: solid('lt2'), ln: lnx('#1F2A44'), name, body: tx(para(run('세로쓰기 시험 문장 ABC 123', { sz: 2000 })), `<a:bodyPr vert="${vert}" wrap="square" anchor="t"/>`) });
  return buildDeck([sl(`${v(600000, 'vert', 'vert')}${v(2800000, 'vert270', 'vert270')}${v(5000000, 'eaVert', 'eaVert')}${v(7200000, 'wordArtVert', 'wordArtVert')}${v(9400000, 'horz', 'horz 대조')}`, { layout: 3 })]);
};

decks['fields'] = () => {
  begin();
  const f = (type, t) => `<a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="${type}"><a:rPr lang="ko-KR" sz="2000"/><a:t>${t}</a:t></a:fld>`;
  return buildDeck([sl(`${title('필드: 쪽 번호·날짜')}${textBox(609600, 1500000, 8000000, 3000000, para(run('쪽 번호: ', { sz: 2000 }) + f('slidenum', '1')) + para(run('날짜1: ', { sz: 2000 }) + f('datetime1', '2026-12-17')) + para(run('날짜 서식 4: ', { sz: 2000 }) + f('datetime4', '2026년 12월 17일')) + para(run('고정 글자와 필드 사이 run 분리', { sz: 2000 })), { name: '필드 상자' })}`)]);
};

// ── 차트 ───────────────────────────────────────────────────────────────
const CATS = ['1분기', '2분기', '3분기', '4분기'];
const SERIES = [['사과', [12, 19, 14, 22]], ['배', [8, 11, 17, 13]], ['포도', [5, 9, 7, 16]]];
const strRef = (f, arr) => `<c:strRef><c:f>${f}</c:f><c:strCache><c:ptCount val="${arr.length}"/>${arr.map((v, i) => `<c:pt idx="${i}"><c:v>${esc(v)}</c:v></c:pt>`).join('')}</c:strCache></c:strRef>`;
const numRef = (f, arr) => `<c:numRef><c:f>${f}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="${arr.length}"/>${arr.map((v, i) => `<c:pt idx="${i}"><c:v>${v}</c:v></c:pt>`).join('')}</c:numCache></c:numRef>`;
const COLORS = ['accent1', 'accent2', 'accent3', 'accent4'];
const serSp = (i, line) => `<c:spPr>${line ? `<a:ln w="28575" cap="rnd">${solid(COLORS[i])}<a:round/></a:ln>` : solid(COLORS[i])}</c:spPr>`;
const serTx = (i, name) => `<c:tx>${strRef(`Sheet1!$${'BCD'[i]}$1`, [name])}</c:tx>`;
const catAx = '<c:catAx><c:axId val="111"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:numFmt formatCode="General" sourceLinked="0"/><c:majorTickMark val="out"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="222"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx>';
const valAx = (id, cross, pos) => `<c:valAx><c:axId val="${id}"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="${pos}"/><c:majorGridlines><c:spPr><a:ln w="9525"><a:solidFill><a:srgbClr val="D9D9D9"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode="General" sourceLinked="0"/><c:majorTickMark val="out"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="${cross}"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>`;
const dLbls = '<c:dLbls><c:showLegendKey val="0"/><c:showVal val="1"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/><c:showBubbleSize val="0"/></c:dLbls>';
const catVal = (i, vals) => `<c:cat>${strRef('Sheet1!$A$2:$A$5', CATS)}</c:cat><c:val>${numRef(`Sheet1!$${'BCD'[i]}$2:$${'BCD'[i]}$5`, vals)}</c:val>`;
const chartSpace = (ttl, plot, legend = true) => `${X}<c:chartSpace xmlns:c="${NS_C}" xmlns:a="${NS_A}" xmlns:r="${NS_R}"><c:roundedCorners val="0"/><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1800" b="1"/></a:pPr><a:r><a:rPr lang="ko-KR" sz="1800" b="1"/><a:t>${esc(ttl)}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title><c:autoTitleDeleted val="0"/><c:plotArea><c:layout/>${plot}</c:plotArea>${legend ? '<c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>' : ''}<c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1200"/></a:pPr><a:endParaRPr lang="ko-KR"/></a:p></c:txPr></c:chartSpace>`;
const sers = (kind) => SERIES.map(([n, v], i) => {
  const head = `<c:idx val="${i}"/><c:order val="${i}"/>${serTx(i, n)}`;
  if (kind === 'bar') return `<c:ser>${head}${serSp(i)}<c:invertIfNegative val="0"/>${catVal(i, v)}</c:ser>`;
  if (kind === 'line') return `<c:ser>${head}${serSp(i, true)}<c:marker><c:symbol val="circle"/><c:size val="7"/></c:marker>${catVal(i, v)}<c:smooth val="0"/></c:ser>`;
  if (kind === 'area') return `<c:ser>${head}${serSp(i)}${catVal(i, v)}</c:ser>`;
  return `<c:ser>${head}${serSp(i, true)}<c:marker><c:symbol val="none"/></c:marker>${catVal(i, v)}</c:ser>`; // radar
});
const CHARTS = {
  '막대(묶음 가로)': () => chartSpace('가로 막대 묶음', `<c:barChart><c:barDir val="bar"/><c:grouping val="clustered"/><c:varyColors val="0"/>${sers('bar').join('')}${dLbls}<c:gapWidth val="80"/><c:axId val="111"/><c:axId val="222"/></c:barChart>${catAx.replace('<c:axPos val="b"/>', '<c:axPos val="l"/>')}${valAx(222, 111, 'b')}`),
  '세로 막대(누적)': () => chartSpace('세로 막대 누적', `<c:barChart><c:barDir val="col"/><c:grouping val="stacked"/><c:varyColors val="0"/>${sers('bar').join('')}<c:gapWidth val="60"/><c:overlap val="100"/><c:axId val="111"/><c:axId val="222"/></c:barChart>${catAx}${valAx(222, 111, 'l')}`),
  '꺾은선': () => chartSpace('꺾은선', `<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>${sers('line').join('')}<c:marker val="1"/><c:axId val="111"/><c:axId val="222"/></c:lineChart>${catAx}${valAx(222, 111, 'l')}`),
  '원형': () => chartSpace('원형', `<c:pieChart><c:varyColors val="1"/><c:ser><c:idx val="0"/><c:order val="0"/>${serTx(0, '사과')}${COLORS.map((c, i) => `<c:dPt><c:idx val="${i}"/><c:bubble3D val="0"/><c:spPr>${solid(c)}</c:spPr></c:dPt>`).join('')}<c:dLbls><c:showLegendKey val="0"/><c:showVal val="0"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="1"/><c:showBubbleSize val="0"/><c:showLeaderLines val="1"/></c:dLbls>${catVal(0, SERIES[0][1])}</c:ser><c:firstSliceAng val="0"/></c:pieChart>`),
  '영역': () => chartSpace('영역', `<c:areaChart><c:grouping val="standard"/><c:varyColors val="0"/>${sers('area').join('')}<c:axId val="111"/><c:axId val="222"/></c:areaChart>${catAx}${valAx(222, 111, 'l')}`),
  '분산형': () => chartSpace('분산형', `<c:scatterChart><c:scatterStyle val="lineMarker"/><c:varyColors val="0"/>${[0, 1].map((i) => `<c:ser><c:idx val="${i}"/><c:order val="${i}"/>${serTx(i, ['계열 가', '계열 나'][i])}<c:spPr><a:ln w="19050"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val="${['diamond', 'square'][i]}"/><c:size val="9"/><c:spPr>${solid(COLORS[i])}</c:spPr></c:marker><c:xVal>${numRef(`Sheet1!$A$2:$A$7`, [1, 2, 3, 4, 5, 6])}</c:xVal><c:yVal>${numRef(`Sheet1!$B$2:$B$7`, i ? [2, 5, 3, 8, 6, 9] : [1, 3, 2, 5, 4, 6])}</c:yVal><c:smooth val="0"/></c:ser>`).join('')}<c:axId val="111"/><c:axId val="222"/></c:scatterChart>${valAx(111, 222, 'b').replace('<c:majorGridlines>', '<c:majorGridlines>')}${valAx(222, 111, 'l')}`),
  '도넛': () => chartSpace('도넛', `<c:doughnutChart><c:varyColors val="1"/><c:ser><c:idx val="0"/><c:order val="0"/>${serTx(0, '배')}${catVal(1, SERIES[1][1])}</c:ser><c:firstSliceAng val="0"/><c:holeSize val="55"/></c:doughnutChart>`),
  '방사형': () => chartSpace('방사형', `<c:radarChart><c:radarStyle val="marker"/><c:varyColors val="0"/>${sers('radar').join('')}<c:axId val="111"/><c:axId val="222"/></c:radarChart>${catAx.replace('<c:axPos val="b"/>', '<c:axPos val="b"/>')}${valAx(222, 111, 'l')}`),
};
export const CHART_KINDS = Object.keys(CHARTS);
decks['charts'] = () => buildDeck(Object.entries(CHARTS).map(([name, make], i) => {
  begin();
  return sl(`${title(`차트: ${name}`)}${frame({ x: 1200000, y: 1400000, w: 9800000, h: 4900000, name: `차트 ${name}` }, `<c:chart xmlns:c="${NS_C}" r:id="rId2"/>`, NS_C)}`, { layout: 2, charts: [['rId2', `chart${i + 1}`, make()]] });
}));

decks['missing-geometry'] = () => {
  begin();
  // spPr/xfrm이 없는 글 도형(기존 앱이 슬라이드 폭 가로 문단으로 대신 둔다), 세로쓰기·빈 상자는 그대로
  const bare = (t, extra = '') => sp({ noXfrm: true, noGeom: true, name: '기하 정보 없음', body: tx(para(run(t, { sz: 2000 })), `<a:bodyPr${extra}/>`) });
  return buildDeck([sl(`${textBox(609600, 400000, 8000000, 600000, para(run('기존 내용(위치 있음)', { sz: 2400, b: true })))}${bare('xfrm 없는 도형 글자 하나')}${bare('xfrm 없는 도형 글자 둘')}${sp({ noXfrm: true, noGeom: true, name: '빈 상자', body: tx('<a:p><a:endParaRPr lang="ko-KR"/></a:p>', '<a:bodyPr/>') })}`, { layout: 3 })]);
};

decks['altcontent-unknown'] = () => {
  begin();
  const alt = `<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" Requires="a14">${sp({ x: 600000, y: 600000, w: 4000000, h: 1200000, fill: solid('accent3'), name: 'AlternateContent 선택', body: tx(para(run('Choice 쪽 도형', { sz: 2000, color: '#FFFFFF' })), '<a:bodyPr anchor="ctr"/>') })}</mc:Choice><mc:Fallback>${sp({ x: 600000, y: 600000, w: 4000000, h: 1200000, fill: solid('accent2'), name: 'AlternateContent 대체', body: tx(para(run('Fallback 쪽 도형', { sz: 2000 })), '<a:bodyPr anchor="ctr"/>') })}</mc:Fallback></mc:AlternateContent>`;
  const body = `${alt}${textBox(600000, 2200000, 9000000, 800000, para(run('AlternateContent·모르는 확장·모르는 파트가 있어도 글자 고치기가 이들을 건드리지 않아야 합니다.', { sz: 1800 })), { name: '편집 대상 문단' })}${sp({ x: 600000, y: 3400000, w: 4000000, h: 1000000, prst: 'rect', fill: solid('accent1'), name: '확장 목록이 붙은 도형', body: tx(para(run('extLst 도형', { sz: 1800, color: '#FFFFFF' })), '<a:bodyPr anchor="ctr"/>') }).replace('</p:spPr>', '</p:spPr>')}`;
  const ext = `<p:extLst><p:ext uri="{D0C5A1E2-0000-4000-8000-00D00E57E572}"><dw:note xmlns:dw="urn:doorwest:synthetic">모르는 확장 요소(그대로 남아야 함)</dw:note></p:ext></p:extLst>`;
  return buildDeck([sl(body, { layout: 3, ext })], {
    extraParts: { 'customXml/item1.xml': `${X}<dw:root xmlns:dw="urn:doorwest:synthetic"><dw:item>모르는 파트(그대로 남아야 함)</dw:item></dw:root>`, 'customXml/_rels/item1.xml.rels': RELS([]), 'ppt/dwUnknown/unknown1.xml': `${X}<dw:unknown xmlns:dw="urn:doorwest:synthetic">알 수 없는 관계 파트</dw:unknown>` },
    extraCT: [['customXml/item1.xml', 'application/xml'], ['ppt/dwUnknown/unknown1.xml', 'application/vnd.doorwest.synthetic+xml']],
    extraPresRels: [['rId50', 'customXml', '../customXml/item1.xml'], ['rId51', 'urn:doorwest:synthetic:unknown', 'dwUnknown/unknown1.xml']],
  });
};

decks['prefix-variant'] = () => {
  begin();
  return buildDeck([sl(`${title('접두어가 다른 덱(d:, pr:, rel:)')}${textBox(609600, 1500000, 8000000, 1200000, para(run('이 덱은 a:·p:·r: 접두어를 d:·pr:·rel:로 바꿨습니다. 요소는 접두어가 아니라 네임스페이스로 알아봐야 합니다.', { sz: 2000 })), { name: '다른 접두어 문단' })}${sp({ x: 609600, y: 3300000, w: 3000000, h: 1200000, prst: 'roundRect', fill: solid('accent1'), name: '도형', body: tx(para(run('도형 글자', { sz: 2000, color: '#FFFFFF' }), { algn: 'ctr' }), '<a:bodyPr anchor="ctr"/>') })}`)], { prefixed: true });
};

decks['large-200'] = () => buildDeck(Array.from({ length: 200 }, (_, i) => {
  begin();
  return sl(`${title(`큰 덱 ${i + 1}번째 장`)}${sp({ ph: '<p:ph idx="1"/>', noXfrm: true, noGeom: true, name: '내용', body: tx(para(run(`${i + 1}번 장 본문 첫 줄입니다. 합성 시험용 글입니다.`, { sz: null })) + para(run(`둘째 줄 ${ko(30)}`, { sz: null })), '<a:bodyPr/>') })}${sp({ x: 9000000 + (i % 5) * 300000, y: 5000000, w: 1200000, h: 900000, prst: ['rect', 'ellipse', 'triangle', 'hexagon', 'star5'][i % 5], fill: solid(COLORS[i % 4]), name: '도형' })}`);
}));

export const FIXTURE_NAMES = Object.keys(decks);
/** 이름 → PPTX 바이트. names를 주면 그것만 만든다(큰 덱은 느리다). */
export function pptxFixtures(names = FIXTURE_NAMES, { eaFont = '맑은 고딕' } = {}) {
  EA_FONT = eaFont;
  return Object.fromEntries(names.map((n) => [n, decks[n]()]));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const fi = process.argv.indexOf('--font');
  const eaFont = fi > 0 ? process.argv[fi + 1] : undefined;
  if (fi > 0) process.argv.splice(fi, 2);
  const out = process.argv[2];
  if (!out) { console.error('사용: node pptx-fixtures.mjs <출력폴더>'); process.exit(2); }
  mkdirSync(out, { recursive: true });
  const manifest = [];
  for (const [n, b] of Object.entries(pptxFixtures(undefined, { eaFont }))) {
    writeFileSync(join(out, `${n}.pptx`), b);
    manifest.push({ name: n, bytes: b.length });
  }
  writeFileSync(join(out, 'manifest.json'), JSON.stringify({ presets: PRESETS.length, charts: CHART_KINDS, decks: manifest }, null, 1));
  console.log(`${manifest.length} decks, ${PRESETS.length} presets → ${out}`);
}
