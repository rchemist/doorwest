// 진입점: 고른 언어의 사전을 먼저 읽고 앱을 불러온다. 앱 모듈의 최상위 t()가 맞는 언어로 정해지게 하려고 순서를 나눈다.
import './polyfills';
import { setupTextScale } from './text-scale.ts';
import { loadLocaleDict } from './i18n.ts';

setupTextScale(); // 기기 글자 크기(Q5)를 앱을 그리기 전에 --fs에 반영한다

await loadLocaleDict();
await import('./main.ts');
