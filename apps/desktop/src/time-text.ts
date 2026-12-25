import { currentLang } from './i18n';

/** 보관한 때: 오늘이면 시각만, 아니면 날짜와 시각. */
export function clockTime(at: number, now = Date.now()): string {
  const when = new Date(at);
  const today = when.toDateString() === new Date(now).toDateString();
  return new Intl.DateTimeFormat(currentLang(), {
    ...(today ? {} : { month: 'long', day: 'numeric' }),
    hour: 'numeric',
    minute: '2-digit',
  }).format(when);
}
