const DAY = 24 * 60 * 60 * 1000;
/** 다음에 확인할 때: 확인했으면 하루 뒤, "나중에"를 눌렀으면 이레 뒤. */
export const nextCheck = (now: number, what: 'checked' | 'later'): number => now + (what === 'later' ? 7 : 1) * DAY;
