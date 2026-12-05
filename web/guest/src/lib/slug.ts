/** The event slug from a guest page path like `/e/<slug>/`, or null when the path is not a guest page. */
export function slugFromPath(path: string): string | null {
  const m = /^\/e\/([^/]+)/.exec(path);
  if (!m) return null;
  try {
    return decodeURIComponent(m[1]);
  } catch {
    return m[1];
  }
}
