// 변경 카드: 에이전트가 문서에 쓴 것과 되돌리기.
//  - 항목 되돌리기: 그 문서의 지금 changeSeq가 그 항목의 결과와 같고(그 뒤로 아무도 안 고침),
//    마지막 항목일 때만 studio undo 한 번.
//  - 모두 되돌리기: 요청의 첫 쓰기 직전에 뜬 사본을 같은 탭에 다시 싣는다.
import { button, changeLabel, el, iconLine } from './ai-cards';
import type { AgentChange, ToolSummary } from './ai-client';
import { confirmDialog, notice } from './dialog';
import { HwpEditor } from './hwp-editor';
import { resolveHwpctrl } from './hwp-sdk';
import { t, tx } from './i18n';
import { OfficeEditor } from './office-editor';
import type { Tab, TabBar } from './tabs';

interface Item {
  docId: string;
  before: number;
  after: number;
  /** Office 문서: 이 쓰기가 남긴 undo 단계 수(HWP는 studio가 한 단계로 묶는다). */
  steps: number;
  /** 그 쓰기 때의 Office 내보내기 번호. 바뀌었으면 이 항목은 되돌릴 수 없다. */
  epoch: number;
  state: 'applied' | 'undone';
  group: Group;
  row: HTMLElement;
  undo: HTMLButtonElement;
  stateText: HTMLElement;
}

/** 한 요청에서 한 문서가 받은 변경 묶음("문서.hwpx — 고침 11건", 펼치면 항목). */
interface Group {
  element: HTMLDetailsElement;
  title: HTMLElement;
  name: string;
}

/** 요청 하나의 변경 카드. */
export class TurnChanges {
  readonly element = el('div', 'ai-card ai-changes');
  private list = el('div', 'ai-change-list');
  private restoreBtn: HTMLButtonElement;
  readonly snapshots = new Map<string, Uint8Array>();
  readonly items: Item[] = [];
  private groups = new Map<string, Group>();

  constructor(private log: ChangeLog) {
    this.element.hidden = true;
    this.restoreBtn = button(t('모두 되돌리기'), () => void this.log.restore(this));
    const foot = el('div', 'ai-buttons');
    foot.append(this.restoreBtn);
    this.element.append(iconLine('doc', t('문서 변경'), 'ai-card-title'), this.list, foot);
  }

  private group(docId: string): Group {
    let group = this.groups.get(docId);
    if (!group) {
      const element = el('details', 'ai-change-doc');
      const title = el('summary');
      element.append(title);
      group = { element, title, name: this.log.nameOf(docId) };
      this.groups.set(docId, group);
      this.list.append(element);
    }
    return group;
  }

  /** `late`: 에이전트의 호출이 끝난 뒤에 적용된 쓰기. */
  add(tool: string, summary: ToolSummary, change: AgentChange, late = false): void {
    if (!change.applied || change.changeSeqAfter === change.changeSeqBefore) return;
    // 결과가 늦었다고 알린 쓰기를 에이전트가 받기도 하면 두 번 온다.
    if (this.items.some((i) => i.docId === change.docId && i.after === change.changeSeqAfter)) return;
    const row = el('div', 'ai-change');
    const text = el('div', 'ai-change-text');
    text.append(el('div', 'ai-detail', changeLabel(tool, summary)));
    if (late) text.append(el('span', 'ai-tag', t('늦게 적용됨')));
    const group = this.group(change.docId);
    const stateText = el('span', 'ai-detail');
    const item: Item = {
      docId: change.docId,
      before: change.changeSeqBefore,
      after: change.changeSeqAfter,
      steps: this.log.stepsOf(change.docId, change.changeSeqAfter),
      epoch: this.log.epochOf(change.docId),
      state: 'applied',
      group,
      row,
      undo: button(t('되돌리기'), () => void this.log.undo(item)),
      stateText,
    };
    item.undo.disabled = true;
    row.append(text, stateText, item.undo);
    // 늦게 알려진 쓰기는 뒤 쓰기보다 앞에 둔다: "마지막 항목" 판정은 순서를 따른다.
    const next = this.items.findIndex((other) => other.docId === item.docId && other.after > item.after);
    if (next === -1) {
      group.element.append(row);
      this.items.push(item);
    } else {
      this.items[next].row.before(row);
      this.items.splice(next, 0, item);
    }
    this.count(group);
    this.element.hidden = false;
    this.log.watch(change.docId);
    this.log.refresh();
  }

  count(group: Group): void {
    const items = this.items.filter((item) => item.group === group);
    const applied = items.filter((item) => item.state === 'applied').length;
    group.title.textContent =
      applied === 0
        ? tx('{name} — 되돌림', { name: group.name })
        : tx('{name} — 고침 {n}건', { name: group.name, n: applied });
  }

  update(): void {
    for (const group of this.groups.values()) this.count(group);
    this.restoreBtn.disabled = !this.items.some(
      (item) => item.state === 'applied' && this.snapshots.has(item.docId) && this.log.has(item.docId),
    );
  }
}

export class ChangeLog {
  private turns: TurnChanges[] = [];
  private watched = new WeakSet<HwpEditor | OfficeEditor>();
  private busy = false;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private tabs: TabBar,
    private progress: (label: string | null) => void,
    /** 되돌리기가 끝나거나 그만둔 뒤(포커스를 돌려놓는다). */
    private settled: () => void,
  ) {}

  turn(): TurnChanges {
    const turn = new TurnChanges(this);
    this.turns.push(turn);
    return turn;
  }

  clear(): void {
    this.turns = [];
  }

  private tab(docId: string): Tab | null {
    return this.tabs.list().find((tab) => tab.docId === docId) ?? null;
  }

  private editor(docId: string): HwpEditor | OfficeEditor | null {
    const editor = this.tab(docId)?.editor;
    return editor instanceof HwpEditor || editor instanceof OfficeEditor ? editor : null;
  }

  stepsOf(docId: string, after: number): number {
    const editor = this.editor(docId);
    return editor instanceof OfficeEditor ? editor.agentSteps(after) : 1;
  }

  epochOf(docId: string): number {
    const editor = this.editor(docId);
    return editor instanceof OfficeEditor ? editor.undoEpoch : 0;
  }

  has(docId: string): boolean {
    return this.editor(docId) !== null;
  }

  nameOf(docId: string): string {
    return this.tab(docId)?.record.name ?? t('닫은 문서');
  }

  watch(docId: string): void {
    const editor = this.editor(docId);
    if (!editor || this.watched.has(editor)) return;
    this.watched.add(editor);
    editor.onContentChanged(() => this.refresh());
  }

  /** 요청의 첫 쓰기 직전 사본. 실패하면 그 문서의 "모두 되돌리기"만 빠진다. */
  async snapshot(turn: TurnChanges, tab: Tab): Promise<void> {
    const editor = tab.editor;
    if (turn.snapshots.has(tab.docId) || !(editor instanceof HwpEditor || editor instanceof OfficeEditor)) return;
    if (editor instanceof HwpEditor) await editor.whenLoaded();
    try {
      turn.snapshots.set(
        tab.docId,
        editor instanceof HwpEditor ? await editor.exportBytes() : await editor.snapshotBytes(),
      );
    } catch (e) {
      console.error('DW ai snapshot failed', e);
    }
  }

  /** 되돌리기 단추를 지금 문서 상태에 맞춘다(자주 불려도 한 번만 읽는다). */
  refresh(): void {
    this.refreshTimer ??= setTimeout(() => {
      this.refreshTimer = null;
      void this.apply();
    }, 100);
  }

  private async apply(): Promise<void> {
    const latest = new Map<string, Item>();
    for (const turn of this.turns) {
      turn.update();
      for (const item of turn.items) {
        item.undo.disabled = true;
        if (item.state === 'applied') latest.set(item.docId, item);
      }
    }
    for (const [docId, item] of latest) {
      const seq = await this.seqOf(docId);
      if (!this.busy) item.undo.disabled = seq !== item.after || this.epochOf(docId) !== item.epoch;
    }
  }

  private async seqOf(docId: string): Promise<number | null> {
    const editor = this.editor(docId);
    if (editor instanceof OfficeEditor) return editor.changeSeq;
    const studio = editor?.studioInstance;
    if (!studio) return null;
    try {
      return (await studio.getDocumentState()).changeSeq;
    } catch {
      return null;
    }
  }

  private mark(item: Item, label: string): void {
    item.state = 'undone';
    item.stateText.textContent = label;
    item.row.classList.add('undone');
    item.undo.hidden = true;
  }

  async undo(item: Item): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    item.undo.disabled = true;
    this.progress(t('되돌리는 중'));
    try {
      const editor = this.editor(item.docId);
      const studio = editor instanceof HwpEditor ? editor.studioInstance : null;
      const ctrl = studio ? resolveHwpctrl(studio) : null;
      const undo = editor instanceof OfficeEditor
        ? () => editor.agentUndo(item.steps)
        : ctrl && (() => ctrl.undo());
      // 단추를 켠 뒤에 사람이 고쳤을 수 있다.
      if (!undo || (await this.seqOf(item.docId)) !== item.after || this.epochOf(item.docId) !== item.epoch) {
        notice(t('그 뒤에 문서가 바뀌어 되돌릴 수 없습니다'));
        return;
      }
      await undo();
      this.mark(item, t('되돌림'));
      // 바로 앞 항목이 이어진 것이면, 지금 상태가 그 항목의 결과다.
      const previous = this.turns
        .flatMap((turn) => turn.items)
        .filter((other) => other.docId === item.docId && other.state === 'applied')
        .pop();
      const seq = await this.seqOf(item.docId);
      if (previous && previous.after === item.before && seq !== null) previous.after = seq;
    } catch (e) {
      console.error('DW ai undo failed', e);
      notice(t('되돌리지 못했습니다'));
    } finally {
      this.busy = false;
      this.progress(null);
      this.refresh();
    }
  }

  async restore(turn: TurnChanges): Promise<void> {
    if (this.busy) return;
    const docs = [...new Set(turn.items.filter((i) => i.state === 'applied').map((i) => i.docId))].filter(
      (docId) => turn.snapshots.has(docId) && this.has(docId),
    );
    if (docs.length === 0) return;
    const choice = await confirmDialog({
      title: t('이 요청을 시작하기 전으로 되돌릴까요?'),
      message: `${docs.map((id) => this.nameOf(id)).join('\n')}\n\n${t('그 뒤에 직접 고친 내용도 함께 사라집니다.')}`,
      buttons: [t('되돌리기'), t('취소')],
    });
    if (choice !== 0 || this.busy) return this.settled();
    this.busy = true;
    this.progress(t('되돌리는 중'));
    try {
      for (const docId of docs) {
        const tab = this.tab(docId);
        const bytes = turn.snapshots.get(docId);
        if (!tab || !bytes || !(tab.editor instanceof HwpEditor || tab.editor instanceof OfficeEditor)) continue;
        await tab.editor.restore(bytes, tab.record.name);
        // 이 요청과 그 뒤 요청의 변경은 모두 사라졌다.
        for (const later of this.turns.slice(this.turns.indexOf(turn))) {
          for (const item of later.items) {
            if (item.docId === docId && item.state === 'applied') this.mark(item, t('되돌림'));
          }
        }
        notice(tx('{name}: 요청 전으로 되돌렸습니다', { name: tab.record.name }));
      }
    } catch (e) {
      console.error('DW ai restore failed', e);
      notice(t('되돌리지 못했습니다'));
    } finally {
      this.busy = false;
      this.progress(null);
      this.refresh();
      this.settled();
    }
  }
}
