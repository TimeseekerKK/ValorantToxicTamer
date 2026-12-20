export function parseCooldown(value: string | number | null | undefined): number {
  const raw = value === null || value === undefined ? '' : String(value).trim();
  if (raw === '') return Number.NaN;
  return Number(raw);
}

export function computeNextScrollTop(
  prevScrollTop: number,
  filteredCount: number,
  rowHeight: number,
  viewportHeight: number,
  scopeChanged: boolean,
): number {
  if (scopeChanged || filteredCount <= 0) return 0;
  const maxScroll = Math.max(0, filteredCount * rowHeight - viewportHeight);
  return Math.min(Math.max(0, prevScrollTop), maxScroll);
}

export function clampFocusIndex(
  prevFocus: number | null,
  filteredCount: number,
  scopeChanged: boolean,
): number | null {
  if (scopeChanged || prevFocus === null || filteredCount <= 0) return null;
  return Math.min(Math.max(0, prevFocus), filteredCount - 1);
}

export function prunePageCache<T>(
  cache: Map<number, T>,
  centerIdx: number,
  maxEntries = 1000,
): Map<number, T> {
  if (cache.size <= maxEntries) return cache;
  const entries = Array.from(cache.entries()).sort(
    (a, b) => Math.abs(a[0] - centerIdx) - Math.abs(b[0] - centerIdx),
  );
  return new Map(entries.slice(0, maxEntries));
}

export function shouldIgnoreListShortcut(
  target: { tagName?: string; isContentEditable?: boolean } | null | undefined,
  modalOpen: boolean,
): boolean {
  if (modalOpen) return true;
  if (!target) return false;
  if (target.isContentEditable) return true;
  const tag = target.tagName?.toUpperCase();
  return tag === 'INPUT' || tag === 'SELECT' || tag === 'TEXTAREA' || tag === 'BUTTON';
}
