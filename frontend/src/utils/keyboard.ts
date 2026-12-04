export const APP_SHORTCUTS = {
  HISTORY_POPUP_SEQUENCE: 'Ctrl+V+Z',
  HISTORY_POPUP_CHORD: 'Ctrl+P',
  HISTORY_POPUP_FALLBACK: 'Ctrl+Shift+V',
  QUICK_ACCESS_DEFAULT: 'Ctrl+Shift+Space',
  QUICK_ACCESS_LEGACY: 'Alt+Space',
  TOGGLE_SIDEBAR: 'Ctrl+B',
  TOGGLE_PREVIEW: 'Ctrl+\\',
  FOCUS_SEARCH: 'Ctrl+F',
  OPEN_SETTINGS: 'Ctrl+,',
} as const;

export function isEditableElement(target: EventTarget | null): boolean {
  if (!target || typeof HTMLElement === 'undefined' || !(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
}

export function normalizeShortcut(shortcut: string): string {
  const parts = shortcut
    .split('+')
    .map((p) => p.trim())
    .filter(Boolean);
  const modifiers: string[] = [];
  const keys: string[] = [];

  for (const part of parts) {
    const lower = part.toLowerCase();
    if (lower === 'ctrl' || lower === 'control' || lower === 'commandorcontrol' || lower === 'cmdorctrl') {
      if (!modifiers.includes('Ctrl')) modifiers.push('Ctrl');
    } else if (lower === 'alt' || lower === 'option') {
      if (!modifiers.includes('Alt')) modifiers.push('Alt');
    } else if (lower === 'shift') {
      if (!modifiers.includes('Shift')) modifiers.push('Shift');
    } else if (lower === 'meta' || lower === 'cmd' || lower === 'command' || lower === 'super' || lower === 'win') {
      if (!modifiers.includes('Meta')) modifiers.push('Meta');
    } else if (lower === 'space') {
      keys.push('Space');
    } else if (lower.length === 1) {
      keys.push(lower.toUpperCase());
    } else {
      keys.push(part);
    }
  }

  const order = ['Ctrl', 'Alt', 'Shift', 'Meta'];
  modifiers.sort((a, b) => order.indexOf(a) - order.indexOf(b));
  return [...modifiers, ...keys].join('+');
}

export interface ShortcutConflict {
  shortcut: string;
  actions: string[];
}

export function findShortcutConflicts(bindings: Record<string, string>): ShortcutConflict[] {
  const map = new Map<string, string[]>();
  for (const [action, raw] of Object.entries(bindings)) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const normalized = normalizeShortcut(trimmed);
    const list = map.get(normalized) ?? [];
    list.push(action);
    map.set(normalized, list);
  }

  const conflicts: ShortcutConflict[] = [];
  for (const [shortcut, actions] of map.entries()) {
    if (actions.length > 1) {
      conflicts.push({ shortcut, actions });
    }
  }
  return conflicts;
}

export function isShortcutMatch(
  e: Pick<KeyboardEvent, 'ctrlKey' | 'shiftKey' | 'altKey' | 'metaKey' | 'key' | 'code'>,
  shortcut: string
): boolean {
  const parts = shortcut
    .split('+')
    .map((p) => p.trim().toLowerCase())
    .filter(Boolean);
  if (parts.length === 0) return false;

  const hasCtrl =
    parts.includes('ctrl') ||
    parts.includes('control') ||
    parts.includes('commandorcontrol') ||
    parts.includes('cmdorctrl');
  const hasShift = parts.includes('shift');
  const hasAlt = parts.includes('alt') || parts.includes('option');
  const hasMeta = parts.includes('meta') || parts.includes('cmd');

  const ctrlPressed = e.ctrlKey || (hasCtrl && !hasMeta && e.metaKey);
  if (hasCtrl !== ctrlPressed) return false;
  if (hasShift !== e.shiftKey) return false;
  if (hasAlt !== e.altKey) return false;
  if (hasMeta && !e.metaKey) return false;

  const primaryKeys = parts.filter(
    (p) =>
      ![
        'ctrl',
        'control',
        'commandorcontrol',
        'cmdorctrl',
        'shift',
        'alt',
        'option',
        'meta',
        'cmd',
      ].includes(p)
  );
  if (primaryKeys.length !== 1) return false;
  const keyPart = primaryKeys[0];

  if (keyPart === 'space') return e.code === 'Space' || e.key === ' ';
  if (keyPart === 'enter') return e.key === 'Enter';
  if (keyPart === 'escape') return e.key === 'Escape';
  if (keyPart === '\\' || keyPart === 'backslash') return e.key === '\\' || e.code === 'Backslash';

  return e.key.toLowerCase() === keyPart;
}

export function formatShortcutDisplay(shortcut: string): string {
  return shortcut
    .split('+')
    .map((part) => {
      const p = part.trim();
      if (p.toLowerCase() === 'ctrl') return 'Ctrl';
      if (p.toLowerCase() === 'alt') return 'Alt';
      if (p.toLowerCase() === 'shift') return 'Shift';
      if (p.toLowerCase() === 'space') return 'Space';
      return p.toUpperCase();
    })
    .join(' + ');
}

