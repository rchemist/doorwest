// 저장한 뒤 "바뀜" 표시를 내린다. 저장 바이트를 뽑은 뒤에 고친 것은 파일에 없으므로 표시를
// 남긴다(표시를 잃으면 묻지 않고 닫혀 그 편집이 사라진다).

export interface SaveMarkIo {
  /** 저장 바이트를 뽑기 직전의 편집 번호. 못 읽었으면 null. */
  exported: number | null;
  /** 지금 편집 번호(편집마다 늘어난다). 못 읽으면 null. */
  revision: () => Promise<number | null>;
  /** studio에 저장됨을 알린다(studio의 바뀜 표시를 내린다). */
  notify: () => Promise<unknown>;
}

/**
 * - `clean`: 저장한 내용 그대로다.
 * - `edited`: 쓰는 동안 고쳤다. studio에 알리지 않아 studio도 바뀜으로 남는다.
 * - `edited-late`: 알리는 동안 고쳤다. studio는 깨끗하다고 여기므로 앱이 바뀜을 붙든다.
 */
export async function settleSaved(io: SaveMarkIo): Promise<'clean' | 'edited' | 'edited-late'> {
  const edited = async (): Promise<boolean> => {
    if (io.exported === null) return false;
    const now = await io.revision();
    return now !== null && now !== io.exported;
  };
  if (await edited()) return 'edited';
  await io.notify();
  return (await edited()) ? 'edited-late' : 'clean';
}
