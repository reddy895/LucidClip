import { useEffect, useCallback } from 'react';
import { isEditableElement } from '@/utils';

export interface UsePopupShortcutsOptions {
  searchInputRef: React.RefObject<HTMLInputElement>;
  searchQuery: string;
  onClearSearch: () => void;
  onClosePopup: () => void;
  onTogglePinSelected?: () => void;
  onDeleteSelected?: () => void;
}

export function usePopupShortcuts({
  searchInputRef,
  searchQuery,
  onClearSearch,
  onClosePopup,
  onTogglePinSelected,
  onDeleteSelected,
}: UsePopupShortcutsOptions) {
  const handleKeyDown = useCallback(
    (e: KeyboardEvent) => {
      const inEditable = isEditableElement(e.target);

      // Ctrl+F / Cmd+F or '/' outside input: focus search
      if (
        ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') ||
        (e.key === '/' && !inEditable && !e.ctrlKey && !e.metaKey && !e.altKey)
      ) {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
        return;
      }

      // Escape key behavior:
      if (e.key === 'Escape') {
        e.preventDefault();
        if (searchQuery.trim().length > 0) {
          onClearSearch();
          searchInputRef.current?.focus();
        } else {
          onClosePopup();
        }
        return;
      }

      // Ctrl+P / Cmd+P: toggle pin
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'p') {
        e.preventDefault();
        onTogglePinSelected?.();
        return;
      }

      // Delete or Backspace outside text input: delete selected item
      if (
        (e.key === 'Delete' || e.key === 'Backspace') &&
        !inEditable &&
        document.activeElement !== searchInputRef.current
      ) {
        e.preventDefault();
        onDeleteSelected?.();
        return;
      }
    },
    [
      searchInputRef,
      searchQuery,
      onClearSearch,
      onClosePopup,
      onTogglePinSelected,
      onDeleteSelected,
    ]
  );

  useEffect(() => {
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [handleKeyDown]);
}

export default usePopupShortcuts;
