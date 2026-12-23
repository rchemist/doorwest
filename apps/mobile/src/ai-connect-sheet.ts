// 설정 → AI 연결: 제공자 고르기 → 키·주소 넣기 → 연결 확인(모델 목록으로 시험) →
// 모델 고르기(검색·직접 입력) → 저장. 저장된 뒤에는 상태 한 줄과 [연결 바꾸기]·[연결 끊기].
// 키는 지역 변수에만 두고, 저장 뒤에는 빈 문자열로 비운다. 모듈·JS 상태에 키를 남기지 않는다.
import {
  AI_PRESETS, aiClear, aiConfig, aiErrorMessage, aiKindOf, aiModels, aiPresetOf, aiProviderName, aiSave, aiTestModels,
  type AiConfig, type AiFormat, type AiPreset,
} from './ai-client.ts';
import { t } from './i18n.ts';
import { withProgress } from './progress.ts';

export type AiConnectDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
  /** 저장·끊기 뒤 돌아갈 자리(설정 시트) */
  back: () => void;
};

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

// 기호 글자(✓) 대신 인라인 SVG 아이콘(2026-11-26 규칙): 크기는 app.css에서 글자 크기를 따른다.
const CHECK = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.5 12.5l5 5L19.5 7"/></svg>';

/** 설정 행 부제목. 이어지는 설정 화면에서 갱신한다. */
export function aiSettingsSubtitle(cfg: AiConfig | null): string {
  if (!cfg) return t("키를 넣어 연결해요");
  if (!cfg.model) return t("{provider} · 모델을 골라 주세요", { provider: aiProviderName(cfg.provider) });
  return t("{provider} · {model} 연결됨", { provider: aiProviderName(cfg.provider), model: cfg.model });
}

type Draft = {
  preset: AiPreset;
  format: AiFormat;
  baseUrl: string;
  key: string;
  model: string;
  models: string[] | null; // null이면 아직 확인 전
};

export async function openAiConnectSheet(deps: AiConnectDeps): Promise<void> {
  let cfg: AiConfig | null = null;
  try {
    cfg = await aiConfig();
  } catch { cfg = null; }
  if (cfg && cfg.model) showConnected(deps, cfg);
  else showProviders(deps, cfg);
}

function noticeHtml(): string {
  return `<p class="foot">${t("문서 글은 [요약]이나 [물어보기]를 누를 때만, 보기 전에 확인한 뒤 고른 AI로 보내져요. 요금은 내 키의 제공자 기준이에요.")}</p>`;
}

function showConnected(deps: AiConnectDeps, cfg: AiConfig): void {
  deps.openSheet(
    `<h2>${t("AI 연결")}</h2>
     <div class="group">
       <div class="box ai-on" role="status">
         <span class="ai-on-badge">${CHECK}<span>${t("연결됨")}</span></span>
         <span class="t">${esc(aiProviderName(cfg.provider))}</span>
         <span class="s">${esc(t("모델 {model}", { model: cfg.model }))} · ${cfg.hasKey ? t("키 저장됨") : t("키 없음")}</span>
       </div>
     </div>
     <div data-act="actions" style="padding:8px 0 4px">
       <button type="button" class="mi-save" data-act="change" style="min-height:44px">${t("연결 바꾸기")}</button>
       <button type="button" class="mi-clear" data-act="clear" style="min-height:44px">${t("연결 끊기")}</button>
     </div>
     ${noticeHtml()}`,
    (root) => {
      root.querySelector('[data-act="change"]')!.addEventListener('click', () => showProviders(deps, cfg));
      root.querySelector('[data-act="clear"]')!.addEventListener('click', async () => {
        try {
          await aiClear();
        } catch (e) {
          deps.toast(aiErrorMessage(aiKindOf(e)));
          return;
        }
        deps.toast(t("연결을 끊었어요"));
        deps.back();
      });
    },
  );
}

function showProviders(deps: AiConnectDeps, cfg: AiConfig | null): void {
  deps.openSheet(
    `<h2>${t("AI 연결")}</h2>
     <h3>${t("제공자")}</h3>
     <div class="group" role="group" aria-label="${t("제공자")}">
       ${AI_PRESETS.map((p) => {
         // 지금 연결된 제공자는 눈에 띄게: 강조 테두리 + 체크 아이콘 "연결됨 · 모델".
         const on = cfg?.provider === p.id;
         const sub = !on ? esc(p.baseUrl || t("주소를 넣어 주세요"))
           : `${CHECK} ${cfg!.model ? esc(t("연결됨 · {model}", { model: cfg!.model })) : t("연결됨 · 모델을 골라 주세요")}`;
         return `
         <button type="button" class="row${on ? ' ai-current' : ''}" data-p="${p.id}"${on ? ' aria-current="true"' : ''}>
           <span class="grow"><span class="t">${esc(p.name)}</span><span class="s">${sub}</span></span>
         </button>`;
       }).join('')}
     </div>
     ${noticeHtml()}`,
    (root) => {
      root.querySelectorAll<HTMLButtonElement>('[data-p]').forEach((b) => b.addEventListener('click', () => {
        const preset = aiPresetOf(b.dataset.p ?? 'claude');
        showForm(deps, cfg, {
          preset, format: preset.format, baseUrl: preset.baseUrl, key: '', model: '', models: null,
        });
      }));
    },
  );
}

function showForm(deps: AiConnectDeps, cfg: AiConfig | null, draft: Draft): void {
  const hasKey = cfg?.provider === draft.preset.id && cfg.hasKey;
  deps.openSheet(
    `<h2>${esc(draft.preset.name)}</h2>
     ${draft.preset.id === 'custom' ? `
     <div class="box mi-field">
       <label>${t("형식")}</label>
       <div class="seg cols2" role="group" aria-label="${t("형식")}">
         <button type="button" data-f="openai" aria-pressed="${draft.format === 'openai'}">${t("OpenAI 호환")}</button>
         <button type="button" data-f="anthropic" aria-pressed="${draft.format === 'anthropic'}">${t("Anthropic 호환")}</button>
       </div>
     </div>` : ''}
     <div class="group">
       <div class="box mi-field">
         <label for="ai-base">${t("기본 주소")}</label>
         <input id="ai-base" type="url" inputmode="url" autocomplete="off" autocapitalize="off" spellcheck="false"
           value="${esc(draft.baseUrl)}" placeholder="https://" ${draft.preset.baseEditable ? '' : 'readonly aria-readonly="true"'}/>
       </div>
       <div class="box mi-field">
         <label for="ai-key">${t("API 키")}</label>
         <input id="ai-key" type="password" autocomplete="off" autocapitalize="off" spellcheck="false"
           value="" placeholder="${hasKey ? esc(t("비워 두면 저장된 키를 그대로 둬요")) : ''}"/>
         <p class="foot" id="ai-key-state" role="status" aria-live="polite">${hasKey ? esc(t("저장된 키가 있어요")) : ''}</p>
       </div>
     </div>
     <div style="padding:8px 0 4px">
       <button type="button" class="mi-save" data-act="check" style="min-height:44px">${t("연결 확인")}</button>
     </div>
     <div data-act="models"></div>
     ${noticeHtml()}`,
    (root) => {
      const baseEl = root.querySelector<HTMLInputElement>('#ai-base')!;
      const keyEl = root.querySelector<HTMLInputElement>('#ai-key')!;
      // 키는 가려 보이므로 넣었는지·저장됐는지를 글로 알린다(키 값·길이는 보여 주지 않는다).
      const keyState = root.querySelector<HTMLElement>('#ai-key-state')!;
      const savedKeyText = hasKey ? t("저장된 키가 있어요") : '';
      // 형식 단추로 다시 그릴 때 적던 키를 새 입력 칸에 되돌려 놓고, 모듈 상태에는 남기지 않는다.
      if (draft.key) { keyEl.value = draft.key; draft.key = ''; }
      keyEl.addEventListener('input', () => {
        keyState.textContent = keyEl.value ? t("키를 넣었어요. [연결 확인]을 눌러 주세요") : savedKeyText;
      });
      if (keyEl.value) keyState.textContent = t("키를 넣었어요. [연결 확인]을 눌러 주세요");
      root.querySelectorAll<HTMLButtonElement>('[data-f]').forEach((b) => b.addEventListener('click', () => {
        draft.baseUrl = baseEl.value;
        draft.key = keyEl.value; // 다시 그리는 동안만 쥐고, 새 칸에 되돌린 뒤 바로 비운다
        draft.format = b.dataset.f as AiFormat;
        draft.models = null;
        draft.model = '';
        showForm(deps, cfg, draft);
      }));
      const renderModels = () => {
        const box = root.querySelector<HTMLElement>('[data-act="models"]')!;
        if (!draft.models) { box.innerHTML = ''; return; }
        if (draft.models.length === 0) {
          box.innerHTML = `<p class="foot">${t("모델 목록을 받지 못했어요. 직접 입력해 주세요")}</p>
            <div class="box mi-field"><label for="ai-model">${t("모델 직접 입력")}</label>
            <input id="ai-model" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" value="${esc(draft.model)}"/></div>
            <div style="padding:8px 0 4px"><button type="button" class="mi-save" data-act="save" style="min-height:44px" ${draft.model.trim() ? '' : 'disabled'}>${t("저장")}</button></div>`;
          box.querySelector('#ai-model')!.addEventListener('input', (e) => {
            draft.model = (e.target as HTMLInputElement).value;
            box.querySelector<HTMLButtonElement>('[data-act="save"]')!.disabled = !draft.model.trim();
          });
        } else {
          box.innerHTML = `<h3>${t("모델 고르기")}</h3>
            <div class="box mi-field"><label for="ai-q">${t("모델 검색")}</label>
            <input id="ai-q" type="search" autocomplete="off" value=""/></div>
            <div class="group" data-act="list" role="group" aria-label="${t("모델 고르기")}"></div>
            <div class="box mi-field"><label for="ai-model">${t("모델 직접 입력")}</label>
            <input id="ai-model" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" value="${esc(draft.model)}"/></div>
            <div style="padding:8px 0 4px"><button type="button" class="mi-save" data-act="save" style="min-height:44px" ${draft.model.trim() ? '' : 'disabled'}>${t("저장")}</button></div>`;
          const list = box.querySelector<HTMLElement>('[data-act="list"]')!;
          const paint = (q: string) => {
            const hits = draft.models!.filter((m) => m.toLowerCase().includes(q.trim().toLowerCase())).slice(0, 100);
            list.innerHTML = hits.map((m) => `
              <button type="button" class="row" data-m="${esc(m)}" aria-pressed="${m === draft.model}">
                <span class="grow"><span class="t">${esc(m)}</span></span>
              </button>`).join('');
            // 목록에서 고르면 바로 저장한다(누르는 횟수를 줄이고, 긴 목록 아래 [저장]을 찾지 않게).
            list.querySelectorAll<HTMLButtonElement>('[data-m]').forEach((b) => b.addEventListener('click', () => {
              const input = box.querySelector<HTMLInputElement>('#ai-model')!;
              input.value = b.dataset.m ?? '';
              draft.model = input.value;
              list.querySelectorAll('[data-m]').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
              void saveModel(draft.model);
            }));
          };
          paint('');
          box.querySelector('#ai-q')!.addEventListener('input', (e) => paint((e.target as HTMLInputElement).value));
          box.querySelector('#ai-model')!.addEventListener('input', (e) => {
            draft.model = (e.target as HTMLInputElement).value;
            box.querySelector<HTMLButtonElement>('[data-act="save"]')!.disabled = !draft.model.trim();
          });
        }
        const saveModel = async (picked: string) => {
          const key = keyEl.value;
          const model = picked.trim();
          if (!model) return;
          const base = baseEl.value.trim();
          if (!base) {
            deps.toast(t("주소를 넣어 주세요"));
            return;
          }
          try {
            await withProgress({ title: t("연결하는 중") }, () =>
              aiSave({ provider: draft.preset.id, format: draft.format, baseUrl: base, model, ...(key ? { key } : {}) }));
          } catch (e) {
            deps.toast(aiErrorMessage(aiKindOf(e)));
            return;
          }
          keyEl.value = '';
          draft.key = '';
          draft.model = '';
          deps.toast(t("AI 연결을 저장했어요"));
          deps.back();
        };
        box.querySelector('[data-act="save"]')?.addEventListener('click', () => {
          const input = box.querySelector<HTMLInputElement>('#ai-model');
          void saveModel(input?.value ?? draft.model);
        });
      };
      renderModels();
      root.querySelector('[data-act="check"]')!.addEventListener('click', async () => {
        draft.baseUrl = baseEl.value.trim();
        draft.key = keyEl.value;
        if (!draft.baseUrl) {
          deps.toast(t("주소를 넣어 주세요"));
          return;
        }
        if (draft.preset.keyRequired && !draft.key && !hasKey) {
          deps.toast(t("키를 넣어 주세요"));
          return;
        }
        // 새 키를 넣었거나 주소·형식·제공자를 고쳤으면 저장하지 않고 이 값들로만 시험한다(저장된 연결·키는 그대로).
        // 저장은 아래에서 모델을 골라 [저장]을 누를 때 한 번 일어난다. 키를 비워 둔 채 같은 묶음이면 저장된 키로 시험한다.
        const sameBundle = hasKey && !draft.key && cfg?.provider === draft.preset.id &&
          cfg?.format === draft.format && cfg?.baseUrl === draft.baseUrl;
        const r = await withProgress({ title: t("모델 목록을 받는 중") }, async () => {
          try {
            return sameBundle
              ? await aiModels()
              : await aiTestModels({ format: draft.format, baseUrl: draft.baseUrl, key: draft.key });
          } catch (e) {
            return { ok: false as const, error: { kind: aiKindOf(e) } };
          }
        });
        // 입력 칸의 키는 [저장]까지 그대로 둔다(저장 때 비운다). 모듈 상태에는 남기지 않는다.
        draft.key = '';
        if (!r.ok) {
          keyState.textContent = aiErrorMessage(r.error.kind);
          deps.toast(aiErrorMessage(r.error.kind));
          return;
        }
        keyState.textContent = t("키를 확인했어요. 아래에서 모델을 고르면 저장돼요");
        keyEl.placeholder = t("비워 두면 저장된 키를 그대로 둬요");
        draft.models = [...new Set(r.models)].slice(0, 500); // 네이티브가 준 원래 순서 그대로(정렬 안 함)
        renderModels();
        root.querySelector('#ai-q, #ai-model')?.scrollIntoView({ block: 'nearest' });
      });
    },
  );
}
