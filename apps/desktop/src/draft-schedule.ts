// 임시 보관본을 언제 뜨고 언제 지우는가. DOM·네이티브를 모르는 순수 규칙이다
// (fixtures/draft-schedule.test.mjs). 내용을 뜨고 쓰는 일은 host가 한다.

/** 고치다 멈춘 뒤 이만큼 지나면 뜬다. */
export const IDLE_MS = 5_000;
/** 계속 고쳐도 첫 편집 뒤 이만큼이면 뜬다. */
export const MAX_WAIT_MS = 60_000;
/** 다음 보관까지는 지난번에 내용을 뜨는 데 걸린 시간의 이 배수 이상 기다린다. */
export const BACKOFF = 20;
/** 쓰기에 실패하면 이만큼은 다시 하지 않는다. */
export const RETRY_MS = 30_000;

export interface DraftDoc {
  isDirty(): boolean;
  /** 편집마다 달라지는 번호. */
  seq(): string;
  /** 지금은 뜨지 않는다(한글 조합·끌기 중, 저장할 수 없는 상태). */
  busy(): boolean;
  /** 지금 뜨면 입력 중인 것이 망가진다(시트의 셀 편집). busy()와 달리 오래가도 무시하지 않는다. */
  editing?(): boolean;
  /** 엔진이 멈춰 내용이 없다. 바뀜이 없어 보여도 보관본은 지우지 않는다. */
  lost(): boolean;
  /** 지금 내용. 보관하면 안 되는 문서(암호)면 null. */
  take(): Promise<Uint8Array | null>;
}

export interface DraftHost<K> {
  now(): number;
  newId(): string;
  write(id: string, key: K, bytes: Uint8Array): Promise<void>;
  remove(id: string): Promise<void>;
  /** 남겨 두고 다음에 보이게 한다. */
  release(id: string): Promise<void>;
  failed(error: unknown): void;
}

interface State {
  id: string;
  seen: string | null;
  drafted: string | null;
  editedAt: number;
  firstAt: number | null;
  notBefore: number;
  /** 디스크에 이 탭의 보관본이 있다. */
  stored: boolean;
  /** 마지막 보관본을 뜬 때. 그 뒤에 저장했으면 null. */
  takenAt: number | null;
  /** busy()가 이어진 첫 때. */
  busySince: number | null;
  /** 버리면 올린다. 그 전에 시작한 쓰기가 되살려 놓지 않게 한다. */
  discards: number;
  /** 저장 중인 수. */
  held: number;
  running: Promise<void> | null;
  /** 디스크에 쓰는 중. 버리기는 이것만 기다린다. */
  writing: Promise<void> | null;
}

export class DraftSchedule<K extends DraftDoc> {
  private readonly states = new Map<K, State>();
  /** 한 번에 탭 하나만 뜬다. */
  private busy = false;
  private readonly host: DraftHost<K>;

  constructor(host: DraftHost<K>) {
    this.host = host;
  }

  private state(key: K): State {
    let s = this.states.get(key);
    if (!s) {
      s = {
        id: this.host.newId(), seen: null, drafted: null, editedAt: 0, firstAt: null, notBefore: 0,
        stored: false, takenAt: null, busySince: null, discards: 0, held: 0, running: null, writing: null,
      };
      this.states.set(key, s);
    }
    return s;
  }

  /** 편집 번호를 읽고, 깨끗해진 탭의 보관본을 지우고, 차례가 된 탭 하나를 뜬다. */
  tick(keys: readonly K[]): Promise<void> {
    const now = this.host.now();
    let next: { key: K; s: State } | null = null;
    for (const key of keys) {
      const s = this.state(key);
      if (key.lost() || s.held > 0) continue;
      if (!key.isDirty()) {
        s.firstAt = null;
        s.seen = null;
        s.drafted = null;
        if (s.stored && !s.running) void this.drop(s);
        continue;
      }
      // 조합·끌기의 끝 알림이 빠지면 영영 바쁘다. 최대 기다림만큼 이어지면 무시한다.
      if (!key.busy()) s.busySince = null;
      else s.busySince ??= now;
      const seq = key.seq();
      if (seq !== s.seen) {
        s.seen = seq;
        s.editedAt = now;
        if (seq !== s.drafted) s.firstAt ??= now;
      }
      if (seq === s.drafted) continue;
      s.firstAt ??= now;
      const due = now - s.editedAt >= IDLE_MS || now - s.firstAt >= MAX_WAIT_MS;
      if (!due || now < s.notBefore) continue;
      if (s.busySince !== null && now - s.busySince < MAX_WAIT_MS) continue;
      if (key.editing?.()) continue;
      if (!next || s.firstAt < next.s.firstAt!) next = { key, s };
    }
    if (!next || this.busy) return Promise.resolve();
    return this.run(next.key, next.s);
  }

  private run(key: K, s: State): Promise<void> {
    this.busy = true;
    const work = this.draft(key, s).finally(() => {
      this.busy = false;
      s.running = null;
    });
    s.running = work;
    return work;
  }

  private async draft(key: K, s: State): Promise<void> {
    const seq = key.seq();
    const discards = s.discards;
    const start = this.host.now();
    let took = 0;
    try {
      const bytes = await key.take();
      took = this.host.now() - start;
      if (s.discards !== discards || key.lost()) return;
      if (bytes === null) {
        await this.drop(s);
      } else {
        // 쓰기를 시작하면 디스크에 있을 수 있다. 그동안 버리면 버리는 쪽이 기다렸다 지운다.
        s.stored = true;
        const writing = this.host.write(s.id, key, bytes);
        const settled = writing.catch(() => {});
        s.writing = settled;
        try {
          await writing;
        } finally {
          if (s.writing === settled) s.writing = null;
        }
        if (s.discards !== discards) return;
        s.takenAt = start;
      }
      s.drafted = seq;
      s.firstAt = key.seq() === seq ? null : this.host.now();
      s.notBefore = this.host.now() + took * BACKOFF;
    } catch (error) {
      s.notBefore = this.host.now() + Math.max(RETRY_MS, took * BACKOFF);
      this.host.failed(error);
    }
  }

  private async drop(s: State): Promise<void> {
    s.stored = false;
    s.takenAt = null;
    s.drafted = null;
    try {
      await this.host.remove(s.id);
    } catch (error) {
      this.host.failed(error);
    }
  }

  /** 저장을 시작한다: 뜨던 것을 마저 기다리고, 끝낼 때까지 새로 뜨지 않는다. 돌려준 함수를 저장 뒤에 부른다. */
  async saving(key: K): Promise<(saved: boolean) => Promise<void>> {
    const s = this.state(key);
    s.held += 1;
    await s.running;
    return async (saved) => {
      s.held -= 1;
      if (!saved || this.states.get(key) !== s) return;
      if (!key.isDirty()) {
        await this.discard(key);
        return;
      }
      // 저장하는 동안 고쳤다: 보관본은 두고, 바탕이 새 파일인 것으로 곧 다시 뜬다.
      s.drafted = null;
      s.takenAt = null;
      s.firstAt ??= this.host.now();
    };
  }

  /** 저장했거나 사람이 버렸다. */
  async discard(key: K): Promise<void> {
    const s = this.states.get(key);
    if (!s) return;
    s.discards += 1;
    s.firstAt = null;
    await s.writing;
    if (s.stored) await this.drop(s);
  }

  /** 탭을 닫는다. 엔진이 멈춘 탭의 보관본은 남긴다. */
  async close(key: K): Promise<void> {
    const s = this.states.get(key);
    if (!s) return;
    if (key.lost()) {
      await s.writing;
      if (s.stored) await this.host.release(s.id);
    } else {
      await this.discard(key);
    }
    this.states.delete(key);
  }

  /** 남아 있던 보관본을 이 탭이 이어받는다(되살린 문서). 다음 보관이 그 자리에 쓴다. */
  adopt(key: K, id: string, takenAt: number): void {
    const s = this.state(key);
    s.id = id;
    s.stored = true;
    s.takenAt = takenAt;
    s.seen = s.drafted = key.seq();
    s.firstAt = null;
  }

  /** 이 탭의 보관본을 지우지 않고 목록에 남긴다. 탭의 다음 보관은 새 자리에 쓴다. */
  async keep(key: K): Promise<void> {
    const s = this.states.get(key);
    if (!s) return;
    s.discards += 1;
    if (!s.stored) return;
    const id = s.id;
    const writing = s.writing;
    // 놓아 주기에 실패해도 지우지 않게 먼저 손을 뗀다.
    s.id = this.host.newId();
    s.stored = false;
    s.takenAt = null;
    s.drafted = null;
    s.writing = null;
    const release = async (): Promise<void> => {
      try {
        await this.host.release(id);
      } catch (error) {
        this.host.failed(error);
      }
    };
    // 쓰는 중이면 끝난 뒤에 놓아 준다. 답 없는 쓰기를 부른 쪽이 기다리지 않는다.
    if (writing) void writing.then(release);
    else await release();
  }

  /** 쓰는 중인 것을 waitMs까지 기다린 뒤의 latest(). 그래도 안 끝나면 던진다. */
  async written(key: K, waitMs: number): Promise<{ id: string; takenAt: number } | null> {
    const writing = this.states.get(key)?.writing;
    if (writing) {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const late = new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(new Error('draft-write-timeout')), waitMs);
      });
      await Promise.race([writing, late]).finally(() => clearTimeout(timer));
    }
    return this.latest(key);
  }

  /** 마지막 저장 뒤에 뜬 보관본. 없으면 null. */
  latest(key: K): { id: string; takenAt: number } | null {
    const s = this.states.get(key);
    return s?.stored && s.takenAt !== null ? { id: s.id, takenAt: s.takenAt } : null;
  }
}
