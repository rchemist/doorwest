// 한 번에 채우기 라벨 말 표: 한국어·영어·독일어·프랑스어·스페인어·포르투갈어·
// 일본어·중국어(간체·번체)·베트남어의 항목 말·역할 말·거부 말을 한 파일에 둔다.
// 순수 모듈이다: DOM·엔진·i18n을 import하지 않는다. fill-match.ts(HWP·PDF 칸 찾기)와
// myinfo.ts(칩 힌트)가 같은 표·같은 정규화로 맞춘다.
// 오탐이 늘 위험이라 라틴 말은 보수적으로만 맞춘다:
// 정규화한 라벨 전체, 또는 앞뒤 경계(토큰 경계의 앞부분·뒷부분), 역할 말을 뗀 나머지에서만.
// 예: "Full name"→name, "Username"→거부, "Company name"→org(이름보다 회사가 앞선다),
// "Surname"/"Last name"/"First name"→거부(성을 나눈 칸은 지원하지 않는다).
import type { FieldKey, SlotRole } from './people-types';

export type RoleName = 'student' | 'guardian' | 'applicant';

// 라틴 글자 접기: 소문자 → 결합 문자 떼기 → 다시 합치기(NFC: 한글은 원래 꼴로 돌아온다) → đ→d.
// "Téléphone"→telephone, "Họ và tên"→hovaten, "SĐT"→sdt가 같은 말이 된다.
const fold = (t: string) =>
  t
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .normalize('NFC')
    .replace(/đ/g, 'd');

// 라벨 맞추기 전에 떼는 글자: 공백과 콜론·별·중점·마침표·쉼표·괄호·붙임줄·밑줄·홑따옴표.
// "성 명 : "처럼 띄어 쓴 라벨도 한 말로 맞추게 한다. 밑줄·따옴표는 PDF 칸 이름
// ("student_name", "Parent's name")을 같은 꼴로 맞추려고 덧붙였다.
const STRIP_RE = /[\s:：*·ㆍ.,()\-_'’‘]/g;

/** 라벨을 맞추기 좋은 꼴로: 접고 기호를 걷는다. 한글 라벨은 예전 stripNoise와 같은 값이 나온다. */
export function normalizeLabel(t: string): string {
  return fold(t).replace(STRIP_RE, '');
}

// 라틴 토큰: camelCase·칸 이름의 _·.·[0]·숫자를 경계로 본다("parentPhone"→parent/phone).
// 한글·가나·한자는 통째로 떼어 버린다(비라틴 말은 토큰이 아니라 부분 글자로 맞춘다).
function latinTokens(t: string): string[] {
  const spaced = fold(t)
    .replace(/['’‘]/g, '')
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2');
  return spaced
    .toLowerCase()
    .split(/[^a-z]+/)
    .filter((w) => w.length > 0);
}

// 토큰들을 앞·뒤 경계에서 이은 말: 앞 k개, 뒤 k개, 전부. "Full name"→"full","fullname" / "name".
function edgeJoins(tokens: string[]): { head: string[]; tail: string[]; full: string } {
  const head: string[] = [];
  const tail: string[] = [];
  let h = '';
  for (const w of tokens) {
    h += w;
    head.push(h);
  }
  let u = '';
  for (let k = tokens.length - 1; k >= 0; k--) {
    u = tokens[k] + u;
    tail.push(u);
  }
  return { head, tail, full: h };
}

// 맥락 말 → 사람 역할. [역할, 말]. 한·일·중·베트남 말은 부분 글자로도 맞추고,
// 라틴 말은 토큰 하나(末尾 s 하나는 뺀다: "Parents"→parent)와만 맞춘다.
// "Member"가 어머니가 되거나 "Contact"가 아이가 되는 일을 막으려고.
const ROLE_WORDS: [RoleName, string][] = [
  ['student', '학생'], ['student', '아동'], ['student', '자녀'],
  ['guardian', '법정대리인'], ['guardian', '학부모'], ['guardian', '보호자'], ['guardian', '부모'],
  ['applicant', '신청인'], ['applicant', '신청자'], ['applicant', '본인'],
  ['student', 'Student'], ['student', 'Child'], ['student', 'Pupil'],
  ['student', 'Alumno'], ['student', 'Estudiante'],
  ['student', 'Élève'], ['student', 'Enfant'],
  ['student', 'Aluno'], ['student', 'Criança'],
  ['student', 'Schüler'], ['student', 'Schülerin'], ['student', 'Kind'],
  ['student', '生徒'], ['student', '児童'], ['student', '子ども'], ['student', '学生'],
  ['student', '孩子'], ['student', '子女'], ['student', '學生'],
  ['student', 'Học sinh'], ['student', 'Con'],
  ['guardian', 'Parent'], ['guardian', 'Guardian'], ['guardian', 'Parent/Guardian'],
  ['guardian', 'Mother'], ['guardian', 'Father'],
  ['guardian', 'Padre'], ['guardian', 'Madre'], ['guardian', 'Tutor'],
  ['guardian', 'Parent'], ['guardian', 'Tuteur'],
  ['guardian', 'Responsável'], ['guardian', 'Pai'], ['guardian', 'Mãe'],
  ['guardian', 'Eltern'], ['guardian', 'Erziehungsberechtigte'],
  ['guardian', 'Vater'], ['guardian', 'Mutter'],
  ['guardian', '保護者'], ['guardian', '父母'],
  ['guardian', '家长'], ['guardian', '監護人'], ['guardian', '家長'],
  ['guardian', 'Phụ huynh'], ['guardian', 'Cha'], ['guardian', 'Mẹ'],
  ['applicant', 'Applicant'], ['applicant', 'Solicitante'],
  ['applicant', 'Demandeur'], ['applicant', 'Requerente'], ['applicant', 'Antragsteller'],
  ['applicant', '申請者'], ['applicant', '申请人'], ['applicant', '申請人'],
  ['applicant', 'Người nộp đơn'],
];

// [라벨 말, 어른 항목, 아이 항목]. 어른·아이가 같은 항목이면 같은 키를 둘에 쓴다.
// 라틴 말은 원형 그대로 둔다(모듈이 로드될 때 normalizeLabel로 미리 접는다).
const KEY_WORDS_RAW: [string, FieldKey, FieldKey][] = [
  ['성명', 'name', 'name'], ['이름', 'name', 'name'], ['성함', 'name', 'name'],
  ['학생명', 'name', 'name'], ['아동명', 'name', 'name'], ['신청인', 'name', 'name'], ['보호자명', 'name', 'name'],
  ['Name', 'name', 'name'], ['Full name', 'name', 'name'],
  ['Nombre', 'name', 'name'], ['Nombre completo', 'name', 'name'],
  ['Nom complet', 'name', 'name'], ['Nom et prénom', 'name', 'name'],
  ['Nome', 'name', 'name'], ['Nome completo', 'name', 'name'],
  ['Vor- und Nachname', 'name', 'name'], ['Name des Kindes', 'name', 'name'],
  ['氏名', 'name', 'name'], ['名前', 'name', 'name'], ['お名前', 'name', 'name'],
  ['姓名', 'name', 'name'], ['名字', 'name', 'name'],
  ['Họ và tên', 'name', 'name'], ['Họ tên', 'name', 'name'],
  ['생년월일', 'birth', 'birth'], ['생일', 'birth', 'birth'], ['출생', 'birth', 'birth'],
  ['Date of birth', 'birth', 'birth'], ['Year of birth', 'birth', 'birth'], ['Birth date', 'birth', 'birth'],
  ['Birthday', 'birth', 'birth'], ['DOB', 'birth', 'birth'],
  ['Fecha de nacimiento', 'birth', 'birth'], ['Date de naissance', 'birth', 'birth'],
  ['Data de nascimento', 'birth', 'birth'], ['Geburtsdatum', 'birth', 'birth'],
  ['生年月日', 'birth', 'birth'], ['出生日期', 'birth', 'birth'], ['出生年月日', 'birth', 'birth'],
  ['Ngày sinh', 'birth', 'birth'],
  ['연락처', 'phone', 'phone'], ['전화', 'phone', 'phone'], ['휴대폰', 'phone', 'phone'],
  ['핸드폰', 'phone', 'phone'], ['휴대전화', 'phone', 'phone'],
  ['Phone', 'phone', 'phone'], ['Phone number', 'phone', 'phone'],
  ['Mobile', 'phone', 'phone'], ['Cell', 'phone', 'phone'], ['Tel', 'phone', 'phone'],
  ['Telephone', 'phone', 'phone'], ['Teléfono', 'phone', 'phone'],
  ['Téléphone', 'phone', 'phone'], ['Telefone', 'phone', 'phone'],
  ['Celular', 'phone', 'phone'], ['Telefon', 'phone', 'phone'], ['Handy', 'phone', 'phone'],
  ['Mobilnummer', 'phone', 'phone'],
  ['電話', 'phone', 'phone'], ['電話番号', 'phone', 'phone'],
  ['携帯', 'phone', 'phone'], ['携帯電話', 'phone', 'phone'],
  ['电话', 'phone', 'phone'], ['手机', 'phone', 'phone'],
  ['電話號碼', 'phone', 'phone'], ['手機', 'phone', 'phone'],
  ['Số điện thoại', 'phone', 'phone'], ['Điện thoại', 'phone', 'phone'], ['SĐT', 'phone', 'phone'],
  ['이메일', 'email', 'email'], ['전자우편', 'email', 'email'],
  ['Email', 'email', 'email'], ['E-mail', 'email', 'email'],
  ['Correo', 'email', 'email'], ['Correo electrónico', 'email', 'email'],
  ['Courriel', 'email', 'email'], ['Adresse e-mail', 'email', 'email'],
  ['E-Mail-Adresse', 'email', 'email'],
  ['メール', 'email', 'email'], ['メールアドレス', 'email', 'email'],
  ['电子邮件', 'email', 'email'], ['邮箱', 'email', 'email'], ['電子郵件', 'email', 'email'],
  ['주소', 'address', 'address'], ['거주지', 'address', 'address'],
  ['Address', 'address', 'address'], ['Home address', 'address', 'address'],
  ['Dirección', 'address', 'address'], ['Domicilio', 'address', 'address'],
  ['Adresse', 'address', 'address'], ['Endereço', 'address', 'address'],
  ['Anschrift', 'address', 'address'],
  ['住所', 'address', 'address'], ['地址', 'address', 'address'], ['住址', 'address', 'address'],
  ['Địa chỉ', 'address', 'address'],
  ['학교', 'org', 'school'], ['학교명', 'org', 'school'],
  ['School', 'org', 'school'], ['School name', 'org', 'school'],
  ['Escuela', 'org', 'school'], ['Colegio', 'org', 'school'],
  ['École', 'org', 'school'], ['Escola', 'org', 'school'], ['Schule', 'org', 'school'],
  ['学校', 'org', 'school'], ['学校名', 'org', 'school'], ['學校', 'org', 'school'],
  ['Trường', 'org', 'school'],
  ['학년', 'title', 'grade'],
  ['Grade', 'title', 'grade'], ['Year', 'title', 'grade'],
  ['Curso', 'title', 'grade'], ['Classe', 'title', 'grade'], ['Série', 'title', 'grade'],
  ['Klasse', 'title', 'grade'],
  ['学年', 'title', 'grade'], ['年级', 'title', 'grade'], ['年級', 'title', 'grade'],
  ['Lớp', 'title', 'grade'],
  ['번호', 'number', 'number'], ['출석번호', 'number', 'number'],
  ['Student number', 'number', 'number'], ['Student ID', 'number', 'number'],
  ['No.', 'number', 'number'], ['Número', 'number', 'number'], ['Numéro', 'number', 'number'],
  ['出席番号', 'number', 'number'], ['学号', 'number', 'number'], ['學號', 'number', 'number'],
  ['Số báo danh', 'number', 'number'],
  ['소속', 'org', 'org'], ['회사', 'org', 'org'], ['직장', 'org', 'org'],
  ['Company', 'org', 'org'], ['Organization', 'org', 'org'], ['Employer', 'org', 'org'],
  ['Empresa', 'org', 'org'], ['Entreprise', 'org', 'org'], ['Société', 'org', 'org'],
  ['Firma', 'org', 'org'], ['Arbeitgeber', 'org', 'org'],
  ['会社', 'org', 'org'], ['勤務先', 'org', 'org'], ['所属', 'org', 'org'],
  ['公司', 'org', 'org'], ['单位', 'org', 'org'], ['單位', 'org', 'org'],
  ['Công ty', 'org', 'org'], ['Cơ quan', 'org', 'org'],
  ['직위', 'title', 'title'], ['직급', 'title', 'title'], ['직책', 'title', 'title'],
  ['Job title', 'title', 'title'], ['Position', 'title', 'title'], ['Title', 'title', 'title'],
  ['Cargo', 'title', 'title'], ['Poste', 'title', 'title'], ['Fonction', 'title', 'title'],
  ['Stelle', 'title', 'title'],
  ['役職', 'title', 'title'], ['职位', 'title', 'title'], ['職位', 'title', 'title'], ['职务', 'title', 'title'],
  ['Chức vụ', 'title', 'title'],
];

// 라틴 거부 말: 부분 글자가 아니라 경계에서만 맞추되, 항목 말과 같은 이른-긴 규칙으로 겨룬다.
// "Nom et prénom"의 이름 말(@0)이 "prénom" 거부(@5)보다 앞서 이기고,
// "First name"의 거부(@0)가 "name"(@5)보다 앞서 막는다.
const DENY_WORDS_RAW_LATIN = [
  'Surname', 'Last name', 'First name', 'Given name', 'Family name',
  'Apellido', 'Prénom', 'Nom de famille', 'Sobrenome', 'Nachname', 'Vorname',
  'SSN', 'Social Security', 'Passport', 'Account', 'IBAN', 'Username', 'Signature', 'Maiden name',
];

// 맞추지 않을 라벨(부분 글자). 주민번호·계좌는 저장하지 않는 항목이고,
// 등록번호·학년도·학년반은 '번호'·'학년'과 글자가 겹쳐 잘못 맞추기 쉬운 말이다.
// 겹침 판정은 슬래시를 뗀 글로도 본다("학년/반"). フリガナ는 읽는 법 칸이라 한글이 아니다.
const DENY_WORDS_SUB = ['주민', '계좌', '등록번호', '학년도', '학년반', 'フリガナ', 'ふりがな'];

// '姓'은 글자 하나일 때만 거부한다("姓名"은 이름이다).
const DENY_WORD_EXACT = ['姓'];

// 미리 접어 둔 표: [접은 말, 라틴 여부, 어른 항목|null(거부), 아이 항목|null(거부)].
type WordRow = { word: string; latin: boolean; adult: FieldKey | null; child: FieldKey | null };
const WORDS: WordRow[] = [
  ...KEY_WORDS_RAW.map(([w, a, c]): WordRow => {
    const word = normalizeLabel(w);
    return { word, latin: /^[a-z0-9]+$/.test(word), adult: a, child: c };
  }),
  ...DENY_WORDS_RAW_LATIN.map((w): WordRow => {
    const word = normalizeLabel(w);
    return { word, latin: /^[a-z0-9]+$/.test(word), adult: null, child: null };
  }),
];
const DENY_SUB = DENY_WORDS_SUB.map(normalizeLabel);
const DENY_EXACT = new Set(DENY_WORD_EXACT.map(normalizeLabel));

// 정규화한 역할 말: [역할, 접은 말, 라틴 여부].
const ROLES: [RoleName, string, boolean][] = ROLE_WORDS.map(([role, w]) => {
  const word = normalizeLabel(w);
  return [role, word, /^[a-z0-9]+$/.test(word)];
});

/** 라벨 글 전체가 곧 역할 말인 칸("학생" 혼자 든 칸)을 알아 보는 데 쓴다. */
export function isRoleCell(text: string): boolean {
  const n = normalizeLabel(text);
  if (!n) return false;
  return ROLES.some(([, word, latin]) => (latin ? edgeMatch(word, latinTokens(text)) !== null : n === word));
}

// 라틴 말을 토큰 경계에서 맞춘다. 전체·앞 k개·뒤 k개가 말과 같으면 그 자리(앞은 앞자리,
// 뒤는 뒷자리)를 돌려준다. 경계에 없으면 null.
function edgeMatch(word: string, tokens: string[]): { at: number; full: boolean } | null {
  if (!word || !tokens.length) return null;
  const { head, tail, full } = edgeJoins(tokens);
  if (full === word) return { at: 0, full: true };
  for (const h of head) {
    if (h === word) return { at: 0, full: false };
  }
  for (const u of tail) {
    if (u === word) return { at: -1, full: false }; // 자리는 n에서 마저 잰다
  }
  return null;
}

/** 맥락 글(라벨 앞말·표 위 제목·PDF 위쪽 글) → 역할. 역할 말이 없으면 null. 가장 앞에 나온 말이 이긴다. */
export function roleOf(text: string): SlotRole {
  const n = normalizeLabel(text);
  if (!n) return null;
  const tokens = latinTokens(text);
  let hit: { role: RoleName; at: number; len: number } | null = null;
  for (const [role, word, latin] of ROLES) {
    let at = -1;
    if (!latin) {
      at = n.indexOf(word);
    } else {
      // 토큰 하나와 같은 말: 끝의 s 하나는 단수로 보고 뺀다("Parents"→parent).
      for (let k = 0; k < tokens.length; k++) {
        const tk = tokens[k];
        if (tk === word || (tk.length === word.length + 1 && tk.endsWith('s') && tk.slice(0, -1) === word)) {
          at = k;
          break;
        }
      }
    }
    if (at < 0) continue;
    if (!hit || at < hit.at || (at === hit.at && word.length > hit.len)) hit = { role, at, len: word.length };
  }
  return hit ? hit.role : null;
}

// 정규화한 라벨에서 항목을 찾는다. 가장 앞의 말이 이기고("이메일주소"→이메일,
// "Company name"→회사), 같은 자리면 긴 말이 이긴다("학교명").
// 라틴 말은 edgeMatch(전체·앞·뒤 경계)를 먼저 통과해야 한다("Hotel"의 tel을 막는다).
// 거부는 항목과 같은 판에서 겨뤄 null로 이긴다("First name"의 거부가 name보다 앞선다).
function matchKey(n: string, tokens: string[], childLike: boolean): FieldKey | null {
  if (n === '반') return 'klass';
  let hit: { key: FieldKey | null; at: number; len: number } | null = null;
  for (const { word, latin, adult, child } of WORDS) {
    let at = -1;
    if (!latin) {
      at = n.indexOf(word);
    } else {
      const m = edgeMatch(word, tokens);
      if (!m) continue;
      at = m.at === 0 ? n.indexOf(word) : n.lastIndexOf(word);
    }
    if (at < 0) continue;
    const key = childLike ? child : adult;
    if (!hit || at < hit.at || (at === hit.at && word.length > hit.len)) hit = { key, at, len: word.length };
  }
  return hit ? hit.key : null;
}

/** 라벨 글 → 항목, 또는 null. childLike(아이)면 학교·학년이 아이 항목(school·grade)으로 간다. */
export function labelKey(label: string, childLike: boolean): FieldKey | null {
  const n = normalizeLabel(label);
  if (!n) return null;
  const flat = n.replace(/\//g, '');
  if (DENY_SUB.some((w) => n.includes(w) || flat.includes(w))) return null;
  if (DENY_EXACT.has(n) || DENY_EXACT.has(flat)) return null;
  // 라벨 맨 앞의 역할 말("학생", "Parent")은 사람을 가리킬 뿐 항목이 아니다. 떼고 먼저 맞춰 본다 —
  // "신청인 연락처"가 이름이 아니라 연락처로 맞춰지려고 이 순서가 필요하다.
  let rest = n;
  let stripped = false;
  for (;;) {
    const cand = ROLES.filter(([, w]) => w.length > 0 && rest.startsWith(w)).sort((a, b) => b[1].length - a[1].length)[0];
    if (!cand) break;
    rest = rest.slice(cand[1].length);
    stripped = true;
    if (rest.startsWith('의')) rest = rest.slice(1);
  }
  return (stripped ? matchKey(rest, latinTokens(rest), childLike) : null) ?? matchKey(n, latinTokens(label), childLike);
}

/** 힌트 후보(칸 이름·보조 이름·왼쪽 라벨 따위) 가운데 항목에 걸리는 첫 글자를 고른다.
 *  하나도 걸리지 않으면 null — 칩은 저장된 순서 그대로 띄운다. PDF 칸도 같은 목록을 쓴다.
 *  예전 myinfo.ts의 \b 결함("Date of birth"를 못 찾던 일)은 토큰 경계로 고쳤다. */
export function pickFieldHint(candidates: (string | null | undefined)[]): string | null {
  for (const c of candidates) {
    if (!c) continue;
    if (hintLabelKey(c, true) !== null || hintLabelKey(c, false) !== null) return c;
  }
  return null;
}

// 칸 하나 고칠 때 칩 순서만 정하는 말(한 번에 채우기에는 쓰지 않는다). "담당자"처럼 서류를 받는
// 쪽 칸일 수도 있어 자동으로 채우기엔 위험하지만, 칩을 앞세우는 데는 충분하다.
const HINT_ONLY: [string, FieldKey][] = [
  ['작성자', 'name'], ['담당자', 'name'], ['생년', 'birth'], ['메일', 'email'], ['거주', 'address'],
  ['부서', 'org'], ['학부', 'org'], ['학과', 'org'], ['기관', 'org'],
];

/** 칩 힌트용 항목: 한 번에 채우기 표(labelKey)가 먼저, 없으면 칩 전용 말. */
export function hintLabelKey(label: string, childLike: boolean): FieldKey | null {
  const k = labelKey(label, childLike);
  if (k) return k;
  const n = normalizeLabel(label);
  const hit = HINT_ONLY.find(([w]) => n.includes(w));
  return hit ? hit[1] : null;
}
