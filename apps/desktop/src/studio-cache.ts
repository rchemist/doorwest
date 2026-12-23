// 옛 빌드의 studio가 등록한 service worker와 그 캐시를 지운다. 남아 있으면 앱을 올려도 처음
// 캐시한 studio가 계속 나온다(Windows WebView2는 sw.js를 다시 받지 못해 스스로 갈아타지 않는다).
// 지금 studio는 worker를 등록하지 않는다(docs/architecture.md의 rhwp 빌드 스위치). 편집기 iframe을 만들기 전에 끝낸다 —
// 지운 뒤에 여는 화면은 옛 worker를 거치지 않는다. localStorage·IndexedDB는 건드리지 않는다.

/** 지우기를 기다리는 한도. 넘으면 편집기를 그냥 띄운다. */
export const CLEAR_WAIT_MS = 3000;

export interface StudioCacheStores {
  workers?: Pick<ServiceWorkerContainer, 'getRegistrations'>;
  caches?: Pick<CacheStorage, 'keys' | 'delete'>;
}

/** 지운 개수를 돌려준다. 커스텀 스킴처럼 저장소가 없는 origin은 0이다. */
export async function clearStudioCache(stores: StudioCacheStores): Promise<{ workers: number; caches: number }> {
  const registrations = (await stores.workers?.getRegistrations()) ?? [];
  await Promise.all(registrations.map((r) => r.unregister()));
  const names = (await stores.caches?.keys()) ?? [];
  await Promise.all(names.map((name) => stores.caches?.delete(name)));
  return { workers: registrations.length, caches: names.length };
}

/** 한도 안에서 지운다. 지운 것이 있거나 실패·지연이면 log로 남기고, 던지지 않는다. */
export async function clearWithin(
  stores: StudioCacheStores,
  log: (message: string) => void,
  waitMs = CLEAR_WAIT_MS,
): Promise<void> {
  const t0 = performance.now();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((resolve) => (timer = setTimeout(() => resolve(null), waitMs)));
  try {
    const cleared = await Promise.race([clearStudioCache(stores), late]);
    if (!cleared) log(`studio_cache_clear_timeout ms=${waitMs}`);
    else if (cleared.workers + cleared.caches > 0) {
      log(`studio_cache_cleared workers=${cleared.workers} caches=${cleared.caches} ms=${Math.round(performance.now() - t0)}`);
    }
  } catch (error) {
    log(`studio_cache_clear_failed ${String(error)}`);
  } finally {
    clearTimeout(timer);
  }
}
