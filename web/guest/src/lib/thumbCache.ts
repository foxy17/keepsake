/** Names of the thumbnail caches start with this; bump it if what is stored changes shape. */
export const THUMB_CACHE_PREFIX = 'keepsake-thumbs-v1';

/** Thumbnails kept across visits, by key. Never throws or rejects. */
export interface ThumbCache {
  get(key: string): Promise<Blob | null>;
  put(key: string, jpeg: Blob): void;
  delete(keys: string[]): void;
}

/** `caches` when the browser has the Cache API (it is missing on plain HTTP and in some private modes). */
function cacheStorage(): CacheStorage | undefined {
  return (globalThis as { caches?: CacheStorage }).caches;
}

/** Deletes the caches whose names pass `drop`. Never rejects. */
async function deleteCaches(storage: CacheStorage, drop: (name: string) => boolean): Promise<void> {
  try {
    const names = await storage.keys();
    await Promise.all(names.filter(drop).map((name) => storage.delete(name).catch(() => false)));
  } catch {
    // Nothing to clean up, or the browser will not say.
  }
}

/**
 * The Cache API store for one event at one derivative revision, named
 * `keepsake-thumbs-v1:<event>:<rev>`. Deletes that event's caches of other revisions.
 * Null when the browser has no Cache API or refuses to open it.
 */
export async function openThumbCache(event: string, rev: number): Promise<ThumbCache | null> {
  const storage = cacheStorage();
  if (!storage) return null;
  const eventPrefix = `${THUMB_CACHE_PREFIX}:${event}:`;
  const name = `${eventPrefix}${rev}`;
  let cache: Cache;
  try {
    cache = await storage.open(name);
  } catch {
    return null;
  }
  await deleteCaches(storage, (other) => other.startsWith(eventPrefix) && other !== name);

  // A full or broken store fails every put; stop trying after the first.
  let canPut = true;
  return {
    async get(key) {
      try {
        const res = await cache.match(key);
        return res ? await res.blob() : null;
      } catch {
        return null;
      }
    },
    put(key, jpeg) {
      if (!canPut) return;
      const fail = () => {
        canPut = false;
      };
      try {
        cache.put(key, new Response(jpeg, { headers: { 'Content-Type': 'image/jpeg' } })).catch(fail);
      } catch {
        fail();
      }
    },
    delete(keys) {
      for (const key of keys) cache.delete(key).catch(() => false);
    },
  };
}

/** Deletes every stored thumbnail on this origin (every cache whose name starts with the prefix). Never rejects. */
export async function clearThumbCache(): Promise<void> {
  const storage = cacheStorage();
  if (storage) await deleteCaches(storage, (name) => name.startsWith(THUMB_CACHE_PREFIX));
}
