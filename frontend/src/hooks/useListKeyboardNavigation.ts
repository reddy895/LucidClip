import { useEffect } from 'react';
import { HistoryItem } from '@/types';
import { useApp } from '@/context';
import { isEditableElement } from '@/utils';

export interface UseListKeyboardNavigationProps {
  items: HistoryItem[];
  enabled?: boolean;
}

export function useListKeyboardNavigation({
  items,
  enabled = true,
}: UseListKeyboardNavigationProps): void {
  const { selectedItem, setSelectedItem, copyItem, togglePin, deleteItem, isQuickAccessOpen } =
    useApp();

  useEffect(() => {
    if (!enabled || isQuickAccessOpen || items.length === 0) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (isEditableElement(e.target)) return;
      if (typeof document !== 'undefined' && document.querySelector('[role="dialog"], [role="menu"]')) {
        return;
      }

      const currentIndex = selectedItem
        ? items.findIndex((i) => i.id === selectedItem.id && i.kind === selectedItem.kind)
        : -1;

      // Down arrow
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        const nextIndex = currentIndex < items.length - 1 ? currentIndex + 1 : 0;
        setSelectedItem(items[nextIndex]);
        return;
      }

      // Up arrow
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        const prevIndex = currentIndex > 0 ? currentIndex - 1 : items.length - 1;
        setSelectedItem(items[prevIndex]);
        return;
      }

      // Home / End
      if (e.key === 'Home') {
        e.preventDefault();
        setSelectedItem(items[0]);
        return;
      }

      if (e.key === 'End') {
        e.preventDefault();
        setSelectedItem(items[items.length - 1]);
        return;
      }

      // Enter to copy selected
      if (e.key === 'Enter' && selectedItem) {
        e.preventDefault();
        copyItem(selectedItem);
        return;
      }

      // P to toggle pin
      if (e.key.toLowerCase() === 'p' && selectedItem && !e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        togglePin(selectedItem);
        return;
      }

      // Delete to delete selected
      if ((e.key === 'Delete' || e.key === 'Backspace') && selectedItem) {
        e.preventDefault();
        deleteItem(selectedItem);
        return;
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [items, selectedItem, enabled, isQuickAccessOpen, setSelectedItem, copyItem, togglePin, deleteItem]);
}

