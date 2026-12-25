// 0.3.1까지의 HWP 편집기는 자동 저장을 편집기 안(IndexedDB)에만 두고 앱에서는 보여 주지 않았다.
// 그 행을 앱의 임시 보관본으로 옮길 것을 고르고, 편집기의 자동 저장은 끈다(앱이 대신 보관한다).

export interface LegacyRow {
  id: string;
  fileName: string;
  savedAt: number;
  data?: ArrayBuffer;
  protection?: unknown;
}

export interface LegacyDraft {
  /** 보관본 id. 행 id에서 정해 다시 옮겨도 겹치지 않는다. */
  id: string;
  row: string;
  name: string;
  savedAt: number;
  data: Uint8Array;
}

function hex(text: string, seed: number): string {
  let h = seed >>> 0;
  for (let i = 0; i < text.length; i += 1) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193) >>> 0;
  return h.toString(16).padStart(8, '0');
}

/** 암호로 보호한 것과 빈 것은 두고 온다. 내용은 늘 HWP(5)라 이름도 .hwp다. */
export function legacyDrafts(rows: readonly LegacyRow[]): LegacyDraft[] {
  return rows
    .filter((row) => !row.protection && !!row.data?.byteLength && typeof row.fileName === 'string' && typeof row.id === 'string')
    .map((row) => ({
      id: hex(row.id, 0x811c9dc5) + hex(row.id, 0x050c5d1f),
      row: row.id,
      name: `${row.fileName.replace(/\.(hwp|hwpx|hml)$/i, '')}.hwp`,
      savedAt: row.savedAt,
      data: new Uint8Array(row.data!),
    }));
}

/** 한 행이 실패해도 나머지는 옮긴다. 모두 옮겼으면 true. */
export async function importLegacy(rows: readonly LegacyRow[], put: (draft: LegacyDraft) => Promise<void>): Promise<boolean> {
  let all = true;
  for (const draft of legacyDrafts(rows)) {
    try {
      await put(draft);
    } catch {
      all = false;
    }
  }
  return all;
}

const SETTINGS = 'rhwp-settings';

/** studio 설정에서 자동 저장 두 가지를 끈다. 다른 설정은 그대로 둔다. */
export function quietStudioAutosave(storage: Pick<Storage, 'getItem' | 'setItem'>): void {
  let settings: Record<string, unknown> = {};
  try {
    settings = JSON.parse(storage.getItem(SETTINGS) ?? '{}') ?? {};
  } catch {
    // 깨진 설정은 studio도 기본값으로 읽는다.
  }
  const autosave = { ...(settings.autosave as object | undefined), recoveryEnabled: false, idleSaveEnabled: false };
  storage.setItem(SETTINGS, JSON.stringify({ ...settings, autosave }));
}

const DB = 'rhwpStudioAutosave';
const ROWS = 'drafts';

/** 답하지 않는 IndexedDB를 기다리는 시간. */
const DB_TIMEOUT_MS = 5_000;

/** 없으면 만들지 않는다(빈 저장소를 만들면 studio가 그 안에 자리를 만들지 못한다). */
function openExisting(): Promise<IDBDatabase | null> {
  if (typeof indexedDB === 'undefined') return Promise.resolve(null);
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB);
    let late = false;
    const timer = setTimeout(() => {
      late = true;
      reject(new Error('idb-timeout'));
    }, DB_TIMEOUT_MS);
    // 여기서 그만둔 것만 "저장소 없음"이다. 다른 실패는 던져 다음 시작에 다시 옮긴다.
    let missing = false;
    request.onupgradeneeded = () => {
      missing = true;
      request.transaction?.abort();
    };
    request.onerror = (event) => {
      event.preventDefault();
      clearTimeout(timer);
      if (missing) resolve(null);
      else reject(request.error);
    };
    request.onsuccess = () => {
      clearTimeout(timer);
      if (late) request.result.close();
      else resolve(request.result);
    };
  });
}

async function withRows<T>(mode: IDBTransactionMode, work: (rows: IDBObjectStore) => IDBRequest<T>): Promise<T | null> {
  const db = await openExisting();
  if (!db) return null;
  try {
    if (!db.objectStoreNames.contains(ROWS)) return null;
    return await new Promise<T>((resolve, reject) => {
      const tx = db.transaction(ROWS, mode);
      const request = work(tx.objectStore(ROWS));
      const timer = setTimeout(() => reject(new Error('idb-timeout')), DB_TIMEOUT_MS);
      tx.oncomplete = () => {
        clearTimeout(timer);
        resolve(request.result);
      };
      tx.onabort = tx.onerror = () => {
        clearTimeout(timer);
        reject(tx.error);
      };
    });
  } finally {
    db.close();
  }
}

export const readLegacyRows = async (): Promise<LegacyRow[]> =>
  ((await withRows('readonly', (rows) => rows.getAll())) as LegacyRow[] | null) ?? [];

export const deleteLegacyRow = async (id: string): Promise<void> => {
  await withRows('readwrite', (rows) => rows.delete(id));
};
