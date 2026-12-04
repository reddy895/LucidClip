import { useEffect, useRef } from 'react';
import { useApp } from '@/context';
import { APP_SHORTCUTS, isEditableElement, isShortcutMatch } from '@/utils';

export function useDesktopShortcuts(): void {
  const {
    openQuickAccess,
    closeQuickAccess,
    isQuickAccessOpen,
    toggleSidebar,
    togglePreview,
    setActiveSection,
    settings,
    selectedItem,
    copyItem,
  } = useApp();

  const lastVPressAt = useRef<number>(0);

  useEffect(() => {
    const openHistoryPopup = () => {
      if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
        import('@tauri-apps/api/core')
          .then(({ invoke }) => {
            invoke('show_clipboard_popup').catch(() => {
              openQuickAccess();
            });
          })
          .catch(() => openQuickAccess());
      } else {
        openQuickAccess();
      }
    };

    const handleKeyDown = (e: KeyboardEvent) => {
      const isInput = isEditableElement(e.target);

      // Quick Access: configured shortcut or reliable cross-desktop Ctrl+Shift+Space / Alt+Space
      const configuredQuick = settings.shortcuts.quickAccess || APP_SHORTCUTS.QUICK_ACCESS_DEFAULT;
      if (
        isShortcutMatch(e, configuredQuick) ||
        isShortcutMatch(e, APP_SHORTCUTS.QUICK_ACCESS_DEFAULT) ||
        isShortcutMatch(e, APP_SHORTCUTS.QUICK_ACCESS_LEGACY)
      ) {
        e.preventDefault();
        if (isQuickAccessOpen) {
          closeQuickAccess();
        } else {
          openQuickAccess();
        }
        return;
      }

      // Escape
      if (e.key === 'Escape') {
        if (isQuickAccessOpen) {
          e.preventDefault();
          closeQuickAccess();
          return;
        }
        if (isInput && e.target instanceof HTMLElement) {
          e.target.blur();
          return;
        }
      }

      // If user is focused on an input/textarea, do not intercept single-letter shortcuts
      if (isInput && !e.ctrlKey && !e.metaKey) {
        return;
      }

      // In-app Ctrl+V -> Ctrl+Z sequence fallback (useful on Wayland)
      if (!isInput && (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey) {
        const lowerKey = e.key.toLowerCase();
        const timeoutMs = settings.shortcuts.sequenceTimeoutMs ?? 750;
        if (lowerKey === 'v') {
          lastVPressAt.current = Date.now();
        } else if (lowerKey === 'z' && Date.now() - lastVPressAt.current <= timeoutMs) {
          e.preventDefault();
          lastVPressAt.current = 0;
          openHistoryPopup();
          return;
        } else {
          lastVPressAt.current = 0;
        }
      } else if (!e.ctrlKey && !e.metaKey) {
        lastVPressAt.current = 0;
      }

      // Search focus: "/" or "Ctrl+F"
      if (
        (e.key === '/' && !isInput) ||
        isShortcutMatch(e, APP_SHORTCUTS.FOCUS_SEARCH)
      ) {
        if (isQuickAccessOpen) return;
        e.preventDefault();
        const searchInput = document.querySelector<HTMLInputElement>(
          'input[data-search-input="true"]'
        );
        if (searchInput) {
          searchInput.focus();
          searchInput.select();
        }
        return;
      }

      // Ctrl/Cmd + B: Toggle sidebar
      if (isShortcutMatch(e, APP_SHORTCUTS.TOGGLE_SIDEBAR)) {
        e.preventDefault();
        toggleSidebar();
        return;
      }

      // Ctrl/Cmd + \: Toggle preview panel
      if (isShortcutMatch(e, APP_SHORTCUTS.TOGGLE_PREVIEW)) {
        e.preventDefault();
        togglePreview();
        return;
      }

      // Ctrl/Cmd + P or Ctrl/Cmd + Shift + V (or configured chord): Open clipboard popup / quick access
      const configuredPopup = settings.shortcuts.historyPopup;
      if (
        isShortcutMatch(e, APP_SHORTCUTS.HISTORY_POPUP_CHORD) ||
        isShortcutMatch(e, APP_SHORTCUTS.HISTORY_POPUP_FALLBACK) ||
        (configuredPopup &&
          configuredPopup !== APP_SHORTCUTS.HISTORY_POPUP_SEQUENCE &&
          isShortcutMatch(e, configuredPopup))
      ) {
        e.preventDefault();
        openHistoryPopup();
        return;
      }

      // Ctrl/Cmd + C when no text is selected: copy currently selected history item
      if (
        !isInput &&
        !isQuickAccessOpen &&
        selectedItem &&
        (e.ctrlKey || e.metaKey) &&
        !e.shiftKey &&
        !e.altKey &&
        e.key.toLowerCase() === 'c'
      ) {
        const selection = window.getSelection()?.toString() ?? '';
        if (selection.length === 0) {
          e.preventDefault();
          void copyItem(selectedItem);
          return;
        }
      }

      // Ctrl/Cmd + ,: Settings
      if (isShortcutMatch(e, APP_SHORTCUTS.OPEN_SETTINGS)) {
        e.preventDefault();
        setActiveSection('settings');
        return;
      }

      // Ctrl/Cmd + 1-5 navigation
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey) {
        switch (e.key) {
          case '1':
            e.preventDefault();
            setActiveSection('all');
            break;
          case '2':
            e.preventDefault();
            setActiveSection('clipboard');
            break;
          case '3':
            e.preventDefault();
            setActiveSection('screenshots');
            break;
          case '4':
            e.preventDefault();
            setActiveSection('pinned');
            break;
          case '5':
            e.preventDefault();
            setActiveSection('favorites');
            break;
        }
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [
    isQuickAccessOpen,
    openQuickAccess,
    closeQuickAccess,
    toggleSidebar,
    togglePreview,
    setActiveSection,
    settings.shortcuts,
    selectedItem,
    copyItem,
  ]);
}

