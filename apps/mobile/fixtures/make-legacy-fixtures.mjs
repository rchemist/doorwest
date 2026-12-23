// 구형 Office(97~2003) 합성 시험 문서 만들기(실제 서류 아님). 구형 DOC·XLS·PPT 읽기 확인용.
//   node apps/mobile/fixtures/make-legacy-fixtures.mjs [--libreoffice]
// 항상 만드는 것: legacy-sheet.xls(SheetJS, BIFF8 두 시트·주민·계좌 번호 칸).
// --libreoffice(soffice가 있을 때): legacy-form.doc(문단·표·링크 필드·번호)·legacy-slides.ppt(두 장)를
//   HTML·Flat ODP 원본에서 LibreOffice로 변환한다. 번호는 모두 가짜(검증 숫자만 맞춘 합성 값)다.
import { mkdtempSync, writeFileSync, copyFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { spawnSync } from 'node:child_process';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const XLSX = require(join(here, '../node_modules/xlsx'));

const wb = XLSX.utils.book_new();
XLSX.utils.book_append_sheet(wb, XLSX.utils.aoa_to_sheet([
  ['이름', '주민등록번호', '환급 계좌', '점수'],
  ['홍길동', '900101-1234568', '국민 123456-01-123456', 87],
  ['김철수', '', '', 92.5],
]), '명단');
XLSX.utils.book_append_sheet(wb, XLSX.utils.aoa_to_sheet([['둘째 시트'], ['가나다', 'abc']]), '메모');
writeFileSync(join(here, 'legacy-sheet.xls'), XLSX.write(wb, { bookType: 'xls', type: 'buffer' }));
console.log('legacy-sheet.xls');

if (process.argv.includes('--libreoffice')) {
  const dir = mkdtempSync(join(tmpdir(), 'dw-legacy-'));
  const html = `<html><head><meta charset="utf-8"></head><body>
<h1>이력서 양식(합성)</h1>
<p>안녕하세요. 이 문서는 시험용입니다. <a href="https://example.com/a">링크 글자</a>도 있습니다.</p>
<table border="1"><tr><td>성명</td><td>홍길동</td><td>연락처</td><td>010-1234-5678</td></tr>
<tr><td>주민등록번호</td><td>900101-1234568</td><td></td><td>비고</td></tr></table>
<p>둘째 문단<br>줄바꿈 뒤 글자</p>
<p>환급 계좌: 국민 123456-01-123456</p>
</body></html>`;
  const fodp = `<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.2" office:mimetype="application/vnd.oasis.opendocument.presentation">
<office:body><office:presentation>
<draw:page draw:name="p1" draw:master-page-name="Default">
 <draw:frame presentation:class="title" svg:x="2cm" svg:y="1cm" svg:width="20cm" svg:height="3cm"><draw:text-box><text:p>학부모 안내(합성)</text:p></draw:text-box></draw:frame>
 <draw:frame presentation:class="outline" svg:x="2cm" svg:y="5cm" svg:width="20cm" svg:height="8cm"><draw:text-box><text:list><text:list-item><text:p>첫째 항목 가나다</text:p></text:list-item><text:list-item><text:p>주민번호 900101-1234568</text:p></text:list-item></text:list></draw:text-box></draw:frame>
 <draw:frame svg:x="2cm" svg:y="14cm" svg:width="10cm" svg:height="2cm"><draw:text-box><text:p>글상자 안의 글자</text:p></draw:text-box></draw:frame>
</draw:page>
<draw:page draw:name="p2" draw:master-page-name="Default">
 <draw:frame presentation:class="title" svg:x="2cm" svg:y="1cm" svg:width="20cm" svg:height="3cm"><draw:text-box><text:p>둘째 장 제목</text:p></draw:text-box></draw:frame>
 <draw:frame presentation:class="outline" svg:x="2cm" svg:y="5cm" svg:width="20cm" svg:height="8cm"><draw:text-box><text:list><text:list-item><text:p>English line two</text:p></text:list-item></text:list></draw:text-box></draw:frame>
</draw:page>
</office:presentation></office:body></office:document>`;
  writeFileSync(join(dir, 'legacy-form.html'), html);
  writeFileSync(join(dir, 'legacy-slides.fodp'), fodp);
  const run = (...a) => { const r = spawnSync('soffice', ['--headless', ...a, '--outdir', join(dir, 'out')], { stdio: 'inherit' }); if (r.status !== 0) throw new Error('soffice 실패'); };
  run('--convert-to', 'doc:MS Word 97', '--infilter=HTML (StarWriter)', join(dir, 'legacy-form.html'));
  run('--convert-to', 'ppt', join(dir, 'legacy-slides.fodp'));
  copyFileSync(join(dir, 'out/legacy-form.doc'), join(here, 'legacy-form.doc'));
  copyFileSync(join(dir, 'out/legacy-slides.ppt'), join(here, 'legacy-slides.ppt'));
  rmSync(dir, { recursive: true, force: true });
  console.log('legacy-form.doc legacy-slides.ppt');
}
