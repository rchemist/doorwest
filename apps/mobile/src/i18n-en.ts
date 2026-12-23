// 영문 사전 합본. 묶음마다 i18n-en-<묶음>.ts에 넣고 여기서 펼친다(같은 키가 여러 묶음에 있어도 된다).
import { EN_A } from "./i18n-en-a.ts";
import { EN_B } from "./i18n-en-b.ts";
import { EN_C } from "./i18n-en-c.ts";
import { EN_D } from "./i18n-en-d.ts";
import { EN_E } from "./i18n-en-e.ts";
import { EN_F } from "./i18n-en-f.ts";

export const EN: Record<string, string> = { ...EN_F, ...EN_E, ...EN_D, ...EN_C, ...EN_B, ...EN_A };
