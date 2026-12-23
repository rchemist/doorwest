// 폴더 순수 로직: 트리·경로·개수·정렬·이름 검사. DOM·invoke가 없어 node 단위 테스트에서 그대로 읽는다.
import type { DocMeta, Folder } from './docs.ts';

export type { Folder };

/** 목록에 쓰는 문서 모양. W1이 DocMeta에 folder/thumb를 넣기 전에도 돈다. */
export type DocItem = DocMeta & { folder?: string | null; thumb?: number | null };

export type DocSort = 'recent' | 'name' | 'modified';

export const FOLDER_NAME_MAX = 40;

/** 앞뒤 공백을 뗀다(이름 규칙: 1~40자). */
export const normalizeFolderName = (name: string): string => name.trim();

export type FolderNameError = 'ok' | 'name_empty' | 'name_too_long' | 'name_taken';

/** 같은 부모 아래 형제 이름들과 견준다(대소문자 무시). 고쳐 짓기 때는 자기 이름은 빼고 넘긴다. */
export function validateFolderName(name: string, siblings: string[]): FolderNameError {
  const n = normalizeFolderName(name);
  if (!n) return 'name_empty';
  if ([...n].length > FOLDER_NAME_MAX) return 'name_too_long';
  const low = n.toLowerCase();
  if (siblings.some((s) => s.toLowerCase() === low)) return 'name_taken';
  return 'ok';
}

/** 부모별 자식 폴더. 맨 위(parent null)는 '' 키에, 이름순으로 둔다. */
export function childrenOf(folders: Folder[]): Map<string, Folder[]> {
  const m = new Map<string, Folder[]>();
  for (const f of folders) {
    const k = f.parent ?? '';
    const list = m.get(k) ?? [];
    list.push(f);
    m.set(k, list);
  }
  for (const list of m.values()) list.sort((a, b) => a.name.localeCompare(b.name));
  return m;
}

export const folderById = (folders: Folder[]): Map<string, Folder> => new Map(folders.map((f) => [f.id, f]));

/** 자기 자신과 모든 하위 id. 없는 id면 빈 집합. */
export function subtreeIds(folders: Folder[], rootId: string): Set<string> {
  const kids = childrenOf(folders);
  const out = new Set<string>();
  if (!folders.some((f) => f.id === rootId)) return out;
  const walk = (id: string) => {
    out.add(id);
    for (const c of kids.get(id) ?? []) walk(c.id);
  };
  walk(rootId);
  return out;
}

/** id가 ancestor의 하위(자기 자신 제외)인지. */
export function isInSubtree(folders: Folder[], id: string, ancestor: string): boolean {
  const sub = subtreeIds(folders, ancestor);
  sub.delete(ancestor);
  return sub.has(id);
}

/** 맨 위부터 자기까지의 사슬. 중간에 끊긴 고아는 끊긴 데서 멈춘다. */
export function folderPath(folders: Folder[], id: string): Folder[] {
  const byId = folderById(folders);
  const chain: Folder[] = [];
  let cur = byId.get(id);
  const seen = new Set<string>();
  while (cur && !seen.has(cur.id)) {
    seen.add(cur.id);
    chain.unshift(cur);
    cur = cur.parent == null ? undefined : byId.get(cur.parent);
  }
  return chain;
}

/** 폴더 화면 부제: 상위 경로. 맨 위 폴더는 topLabel만, 하위는 "맨 위 › 학교"처럼 잇는다. */
export function parentPathLabel(folders: Folder[], folder: Folder, topLabel: string): string {
  const chain = folderPath(folders, folder.id);
  const ancestors = chain.slice(0, -1).map((f) => f.name);
  return ancestors.length ? `${topLabel} › ${ancestors.join(' › ')}` : topLabel;
}

const knownIds = (folders: Folder[]): Set<string> => new Set(folders.map((f) => f.id));

/** 문서가 속한 폴더. 지워진 폴더 id가 남았으면 맨 위(null)로 본다. */
export function docFolderOf(doc: DocItem, folders: Folder[]): string | null {
  if (doc.folder == null) return null;
  return knownIds(folders).has(doc.folder) ? doc.folder : null;
}

/** 하위 문서를 모두 센다(폴더 행의 "문서 n개"). */
export function countInSubtree(docs: DocItem[], folders: Folder[], folderId: string): number {
  const sub = subtreeIds(folders, folderId);
  if (!sub.size) return 0;
  const known = knownIds(folders);
  let n = 0;
  for (const d of docs) {
    if (d.folder != null && !known.has(d.folder)) continue; // 고아 문서는 맨 위로 본다
    if (d.folder != null && sub.has(d.folder)) n++;
  }
  return n;
}

/** 맨 위 문서(폴더 없음·모르는 폴더). */
export function topLevelDocs(docs: DocItem[], folders: Folder[]): DocItem[] {
  return docs.filter((d) => docFolderOf(d, folders) == null);
}

/** 특정 폴더(맨 위는 null) 안의 문서. */
export function docsIn(docs: DocItem[], folders: Folder[], folderId: string | null): DocItem[] {
  return docs.filter((d) => docFolderOf(d, folders) === folderId);
}

/** 문서 정렬. recent=연 순(기본) · name=이름순 · modified=고친 순. */
export function sortDocs(docs: DocItem[], sort: DocSort): DocItem[] {
  const arr = [...docs];
  if (sort === 'name') arr.sort((a, b) => a.name.localeCompare(b.name));
  else if (sort === 'modified') arr.sort((a, b) => b.modified_at - a.modified_at || a.name.localeCompare(b.name));
  else arr.sort((a, b) => b.opened_at - a.opened_at || a.name.localeCompare(b.name));
  return arr;
}

/** 옮기기 시트에서 흐리게 둘 대상. rootDisabled는 "맨 위" 행. */
export type MoveTarget = string | null;
export function moveDisabledTargets(
  folders: Folder[],
  docs: { folder: string | null }[],
  moveFolders: { id: string; parent: string | null }[],
): Set<MoveTarget> {
  const out = new Set<MoveTarget>();
  for (const d of docs) out.add(d.folder);
  for (const f of moveFolders) {
    out.add(f.parent);
    for (const id of subtreeIds(folders, f.id)) out.add(id);
  }
  return out;
}
