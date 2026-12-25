// PDF 탭의 고친 내용과 되돌리기. 화면에 기대지 않는 순수 상태라 Node 시험이 그대로 읽는다.
// 원본 바이트는 건드리지 않고, 저장할 때마다 원본에 지금 상태를 처음부터 굽는다(그래서 저장한 뒤에도
// 되돌리기가 이어진다). 좌표는 쪽 좌표(배율 1, 왼쪽 위 원점, pt, 쪽 회전 반영)다.
import type { SignImage } from '../../../mobile/src/sign';

export type SignItem = { id: number; kind: 'sign'; page: number; x: number; y: number; w: number; h: number; sign: SignImage };
export type TextItem = { id: number; kind: 'text'; page: number; x: number; y: number; size: number; text: string };
export type RedactItem = { id: number; kind: 'redact'; page: number; x: number; y: number; w: number; h: number };
export type Item = SignItem | TextItem | RedactItem;

export type FieldValue = string | boolean;
export type DocState = {
  /** 원본과 달라진 칸 값만. */
  readonly values: ReadonlyMap<string, FieldValue>;
  readonly items: readonly Item[];
};

const MAX_STEPS = 200;
type Entry = { state: DocState; rev: number };

export class PdfHistory {
  private current: Entry = { state: { values: new Map(), items: [] }, rev: 0 };
  private past: Entry[] = [];
  private future: Entry[] = [];
  private nextRev = 1;
  private nextId = 1;
  private savedRev = 0;

  get state(): DocState {
    return this.current.state;
  }
  /** 지금 상태의 번호. 저장을 시작할 때 받아 두었다가 markSaved에 넘긴다. */
  get rev(): number {
    return this.current.rev;
  }
  get dirty(): boolean {
    return this.current.rev !== this.savedRev;
  }
  get canUndo(): boolean {
    return this.past.length > 0;
  }
  get canRedo(): boolean {
    return this.future.length > 0;
  }
  /** 원본에 더한 것이 하나도 없다(저장하면 원본 그대로다). */
  get pristine(): boolean {
    return this.state.values.size === 0 && this.state.items.length === 0;
  }

  markSaved(rev: number): void {
    this.savedRev = rev;
  }

  /** 지금 상태를 저장한 적 없는 것으로 둔다(되살린 내용). */
  hold(): void {
    this.savedRev = -1;
  }

  /** 지금 상태만 이어받은 사본. 여기에 더해도 원래 기록은 그대로다. */
  fork(): PdfHistory {
    const copy = new PdfHistory();
    copy.current = this.current;
    copy.nextRev = this.nextRev;
    copy.nextId = this.nextId;
    copy.savedRev = this.savedRev;
    return copy;
  }

  undo(): boolean {
    const prev = this.past.pop();
    if (!prev) return false;
    this.future.push(this.current);
    this.current = prev;
    return true;
  }

  redo(): boolean {
    const next = this.future.pop();
    if (!next) return false;
    this.past.push(this.current);
    this.current = next;
    return true;
  }

  private commit(state: DocState): void {
    this.past.push(this.current);
    if (this.past.length > MAX_STEPS) this.past.shift();
    this.future = [];
    this.current = { state, rev: this.nextRev++ };
  }

  /** 여러 칸을 되돌리기 한 칸으로 넣는다. original은 파일에 적혀 있던 값. 바뀐 것이 없으면 아무것도 안 한다. */
  setValues(changes: { name: string; value: FieldValue; original: FieldValue }[]): boolean {
    const values = new Map(this.state.values);
    let changed = false;
    for (const c of changes) {
      const before = values.has(c.name) ? values.get(c.name)! : c.original;
      if (before === c.value) continue;
      changed = true;
      if (c.value === c.original) values.delete(c.name);
      else values.set(c.name, c.value);
    }
    if (changed) this.commit({ values, items: this.state.items });
    return changed;
  }

  add<T extends Item>(item: Omit<T, 'id'>): T {
    const made = { ...item, id: this.nextId++ } as T;
    this.commit({ values: this.state.values, items: [...this.state.items, made] });
    return made;
  }

  update(id: number, patch: Partial<Omit<SignItem, 'id' | 'kind'>> & Partial<Omit<TextItem, 'id' | 'kind'>>): void {
    const old = this.state.items.find((i) => i.id === id);
    if (!old) return;
    const next = { ...old, ...patch } as Item;
    if (Object.entries(patch).every(([k, v]) => (old as unknown as Record<string, unknown>)[k] === v)) return;
    this.commit({ values: this.state.values, items: this.state.items.map((i) => (i.id === id ? next : i)) });
  }

  remove(id: number): void {
    if (!this.state.items.some((i) => i.id === id)) return;
    this.commit({ values: this.state.values, items: this.state.items.filter((i) => i.id !== id) });
  }
}
