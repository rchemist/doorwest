// 가족 프로필과 한 번에 채우기가 함께 쓰는 항목 이름. 저장 형식과 칸 맞추기가 같은 말을 쓰게 한다.
// 주민등록번호·계좌번호는 항목으로 두지 않는다(저장하지 않는다).
// 라벨은 화면 표시용이지만 여기서 t()를 부르지 않는다: 이 파일은 Node 시험(people.test.mjs)이
// 직접 읽는데, i18n.ts(소유 밖)의 확장자 없는 import가 Node ESM에서 안 읽히기 때문이다.
// 표시는 myinfo.ts의 FIELD_T·personDisplay(리터럴 키)가 맡는다.

/** 사람 한 명이 가질 수 있는 항목. 어른·아이에 따라 보이는 항목이 다르다(ADULT_KEYS·CHILD_KEYS). */
export type FieldKey =
  | 'name' | 'birth' | 'phone' | 'email' | 'address' // 공통
  | 'org' | 'title' // 어른: 소속·직위
  | 'school' | 'grade' | 'klass' | 'number'; // 아이: 학교·학년·반·번호

/** 나와의 관계. 'me'는 늘 한 명. */
export type Relation = 'me' | 'child' | 'spouse' | 'parent' | 'other';

export type Person = {
  id: string; // 'me' 또는 무작위 짧은 글자
  relation: Relation;
  fields: Partial<Record<FieldKey, string>>;
};

/** 칸이 누구의 것인지. 표 위 제목·라벨 앞말("학생", "보호자", "신청인")로 정한다. 모르면 null. */
export type SlotRole = 'student' | 'guardian' | 'applicant' | null;

export const FIELD_LABEL: Record<FieldKey, string> = {
  name: '이름', birth: '생년월일', phone: '휴대전화', email: '이메일', address: '주소',
  org: '소속', title: '직위', school: '학교', grade: '학년', klass: '반', number: '번호',
};

export const ADULT_KEYS: FieldKey[] = ['name', 'birth', 'phone', 'email', 'address', 'org', 'title'];
export const CHILD_KEYS: FieldKey[] = ['name', 'birth', 'school', 'grade', 'klass', 'number', 'phone', 'address'];

export const RELATION_LABEL: Record<Relation, string> = { me: '나', child: '아이', spouse: '배우자', parent: '부모', other: '기타' };
