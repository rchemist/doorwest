// AI에게 넘기기의 순수 함수: 질문 고르기·글 합치기·가린 곳 수 세기.
// 키·서버·네트워크를 쓰지 않는다. 번호 가리기는 보내기 전 점검과 같은 규칙(pii-find)을 쓴다.
// DOM·Tauri와 무관하므로 node 시험이 바로 읽는다.
import { findPii, maskText } from './pii-find.ts';
import { t } from './i18n.ts';

export type AiQuestionId = 'summary' | 'deadline' | 'howto';

export type AiQuestion = { id: AiQuestionId; label: string; text: string };

/** 질문 고르기 세 개. label은 시트 행, text는 실제로 복사·공유되는 질문 문장. en 로케일에서는 AI에게 영어로 묻는다. */
export const AI_QUESTIONS: AiQuestion[] = [
  { id: 'summary', label: t("세 줄로 요약"), text: t("이 문서를 세 줄로 요약해 줘.") },
  { id: 'deadline', label: t("기한·준비물 알려줘"), text: t("이 문서의 기한과 준비물을 알려 줘.") },
  { id: 'howto', label: t("이 서류 어떻게 채우나요"), text: t("이 서류를 어떻게 채우면 돼?") },
];

/** 미리 보기에 들어가는 문서 글의 앞쪽 상한(자). 넘으면 앞에서부터 자른다. */
export const AI_HANDOFF_LIMIT = 30000;

/** 긴 글을 잘랐을 때 끝에 붙는 한 줄. */
export const AI_HANDOFF_OMIT_LINE = t("(뒤는 길어서 생략)");

const byId = new Map<AiQuestionId, AiQuestion>(AI_QUESTIONS.map((q) => [q.id, q]));

export function aiQuestionOf(id: AiQuestionId): AiQuestion {
  return byId.get(id) ?? AI_QUESTIONS[0];
}

/** 번호를 가린 글과 가린 곳 수. 규칙은 보내기 전 점검과 같다(findPii·maskText). */
export function maskForHandoff(raw: string): { masked: string; count: number } {
  const found = findPii(raw);
  return { masked: maskText(raw, found), count: found.length };
}

/** 긴 가린 글은 앞에서부터 자르고 생략 한 줄을 붙인다. */
export function truncateForHandoff(masked: string, limit: number = AI_HANDOFF_LIMIT): string {
  if (masked.length <= limit) return masked;
  return `${masked.slice(0, limit)}\n${AI_HANDOFF_OMIT_LINE}`;
}

/** 실제로 복사·공유되는 글 한 덩이: 질문 문장 + 구분선 + 번호를 가린 문서 글. */
export function buildHandoffText(question: string, masked: string): string {
  return `${question}\n---\n${truncateForHandoff(masked)}`;
}

export type AiHandoff = { question: AiQuestion; masked: string; count: number; text: string };

/** 질문 id와 문서 원문에서 시트·복사·공유가 같이 쓰는 글(text) 한 개를 만든다. */
export function buildHandoff(id: AiQuestionId, raw: string): AiHandoff {
  const question = aiQuestionOf(id);
  const { masked, count } = maskForHandoff(raw);
  return { question, masked, count, text: buildHandoffText(question.text, masked) };
}
