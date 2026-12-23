// 바깥 에이전트(앱 전역 MCP 토큰)의 위험한 호출을 묻는 창. 에이전트 턴 밖이라 AI 패널이 아니라 따로 띄운다.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ACTION_LABELS, button, el, iconLine, summaryText, toolLabel } from './ai-cards';
import type { ToolSummary } from './ai-client';
import { t, tx } from './i18n';

interface Request {
  requestId: string;
  client: string | null;
  tool: string;
  summary: ToolSummary;
  sessionScope: boolean;
}

/** 한 번에 하나만 보인다. 맨 앞이 지금 떠 있는 것. */
const queue: Request[] = [];
let close: (() => void) | null = null;

function drop(requestId: string): void {
  const index = queue.findIndex((r) => r.requestId === requestId);
  if (index < 0) return;
  queue.splice(index, 1);
  if (index === 0) {
    close?.();
    show();
  }
}

function show(): void {
  const request = queue[0];
  if (!request || close) return;
  const { requestId, summary } = request;
  const backdrop = el('div', 'dialog-backdrop');
  const box = el('div', 'dialog');
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  box.tabIndex = -1;

  const answer = (allow: boolean, sessionScope = false): void => {
    void invoke('mcp_permission_answer', { requestId, allow, sessionScope });
    drop(requestId);
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') answer(false);
  };
  close = () => {
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
    close = null;
  };

  const what = summary.action ? ACTION_LABELS[summary.action]() : toolLabel(request.tool);
  box.append(
    iconLine('shield', tx('허용할까요: {tool}', { tool: what }), 'ai-card-title'),
    el('div', 'dialog-message', tx('요청한 곳: {name}', { name: request.client ?? t('다른 AI 앱') })),
    el('div', 'dialog-message ai-select', summaryText(summary)),
  );
  const row = el('div', 'dialog-buttons');
  row.append(button(t('이번만 허용'), () => answer(true), true));
  if (request.sessionScope) row.append(button(t('이번 세션 동안 허용'), () => answer(true, true)));
  row.append(button(t('거부'), () => answer(false)));
  box.append(row);
  backdrop.append(box);
  document.body.append(backdrop);
  document.addEventListener('keydown', onKey);
  // 치던 Enter·Space가 허용이 되지 않게 단추가 아니라 창에 둔다.
  box.focus();
}

export async function listenMcpPermissions(): Promise<void> {
  await listen<Request>('mcp-permission', ({ payload }) => {
    queue.push(payload);
    show();
  });
  await listen<{ requestId: string }>('mcp-permission-closed', ({ payload }) => drop(payload.requestId));
}
