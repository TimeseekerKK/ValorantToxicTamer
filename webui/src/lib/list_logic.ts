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

export function splitHighlightParts(
  text: string,
  query: string,
): Array<{ text: string; match: boolean }> {
  const needle = query.trim();
  if (!needle || !text) {
    return [{ text, match: false }];
  }
  const lowerText = text.toLowerCase();
  const lowerNeedle = needle.toLowerCase();
  if (lowerText.length !== text.length || lowerNeedle.length !== needle.length) {
    return [{ text, match: false }];
  }
  const parts: Array<{ text: string; match: boolean }> = [];
  let cursor = 0;
  while (cursor < text.length) {
    const idx = lowerText.indexOf(lowerNeedle, cursor);
    if (idx < 0) {
      parts.push({ text: text.slice(cursor), match: false });
      break;
    }
    if (idx > cursor) {
      parts.push({ text: text.slice(cursor, idx), match: false });
    }
    parts.push({ text: text.slice(idx, idx + needle.length), match: true });
    cursor = idx + needle.length;
  }
  return parts.length > 0 ? parts : [{ text, match: false }];
}

export function sanitizeSingleLineMessage(raw: string): string {
  return raw.replace(/[\r\n]+/g, ' ').trim();
}

export function isImeEvent(
  e: { isComposing?: boolean; keyCode?: number },
  composing = false,
): boolean {
  return Boolean(composing || e.isComposing || e.keyCode === 229);
}
