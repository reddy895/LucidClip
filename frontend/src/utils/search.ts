import { HistoryItem, SearchQuery } from '@/types';

/**
 * Filter and sort a unified history list for the search workspace.
 * Kept pure so both live and mock data sources share identical behavior.
 */
export function filterHistory(items: HistoryItem[], query: SearchQuery): HistoryItem[] {
  const q = query.text.trim().toLowerCase();

  const filtered = items.filter((item) => {
    if (query.onlyPinned && !item.isPinned) return false;
    if (query.onlyFavorites && !item.isFavorite) return false;

    if (
      query.filter === 'text' &&
      (item.kind !== 'clipboard' ||
        !['text', 'multiline', 'json', 'color_code', 'path'].includes(item.contentType))
    ) {
      return false;
    }
    if (query.filter === 'code' && (item.kind !== 'clipboard' || item.contentType !== 'code')) {
      return false;
    }
    if (query.filter === 'url' && (item.kind !== 'clipboard' || item.contentType !== 'url')) {
      return false;
    }
    if (query.filter === 'images' && (item.kind !== 'clipboard' || item.contentType !== 'image')) {
      return false;
    }
    if (query.filter === 'files' && (item.kind !== 'clipboard' || item.contentType !== 'files')) {
      return false;
    }
    if (query.filter === 'screenshots' && item.kind !== 'screenshot') {
      return false;
    }

    if (!q) return true;

    const tokens = q.split(/\s+/).filter(Boolean);
    const haystack =
      item.kind === 'clipboard'
        ? [
            item.content,
            item.sourceApp,
            item.language,
            item.contentType,
            item.imageWidth != null && item.imageHeight != null
              ? `${item.imageWidth}x${item.imageHeight}`
              : null,
            item.fileCount != null ? String(item.fileCount) : null,
          ]
        : [
            item.ocrText,
            item.captureType,
            'screenshot',
            `${item.width}x${item.height}`,
          ];

    const searchable = haystack
      .filter((part): part is string => Boolean(part))
      .join(' ')
      .toLowerCase();

    if (tokens.every((token) => searchable.includes(token))) {
      return true;
    }

    return searchable.replace(/\s+/g, '').includes(q.replace(/\s+/g, ''));
  });

  filtered.sort((a, b) => {
    if (query.sort === 'newest') {
      return new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime();
    }
    if (query.sort === 'oldest') {
      return new Date(a.createdAt).getTime() - new Date(b.createdAt).getTime();
    }
    if (query.sort === 'char_count') {
      const aLen = a.kind === 'clipboard' ? a.charCount : a.ocrText?.length ?? 0;
      const bLen = b.kind === 'clipboard' ? b.charCount : b.ocrText?.length ?? 0;
      return bLen - aLen;
    }
    if (query.sort === 'source_app') {
      const aApp = a.kind === 'clipboard' ? a.sourceApp || '' : 'Screenshot';
      const bApp = b.kind === 'clipboard' ? b.sourceApp || '' : 'Screenshot';
      return aApp.localeCompare(bApp);
    }
    return 0;
  });

  return filtered;
}
