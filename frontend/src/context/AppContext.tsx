import React, { createContext, useContext, useState, useEffect, useCallback, useRef } from 'react';
import {
  NavigationSection,
  HistoryItem,
  ClipboardEntry,
  ScreenshotEntry,
  SearchFilterType,
  SortOrder,
  AppSettings,
  CaptureType,
  ScreenshotRegion,
  ClipboardDiagnostics,
  ClipboardMonitorStatus,
} from '@/types';
import {
  clipboardService,
  screenshotService,
  settingsService,
  storageService,
  isTauri,
  StorageStats,
  DEFAULT_SETTINGS,
} from '@/services';
import { listen } from '@tauri-apps/api/event';
import {
  DbClipboardDto,
  mapDtoToEntry as mapClipboardDtoToEntry,
} from '@/services/tauri/TauriClipboardService';
import {
  CLIPBOARD_EVENT_NAME,
  CLIPBOARD_STATUS_EVENT_NAME,
  mergeClipboardEntry,
  mergeClipboardHistory,
  validateClipboardEventPayload,
} from '@/utils/clipboardSync';
import { useToast } from './ToastContext';

interface AppContextValue {
  // Navigation & Layout
  activeSection: NavigationSection;
  setActiveSection: (sec: NavigationSection) => void;
  selectedItem: HistoryItem | null;
  setSelectedItem: (item: HistoryItem | null) => void;
  isPreviewVisible: boolean;
  setIsPreviewVisible: (visible: boolean) => void;
  togglePreview: () => void;
  isSidebarCollapsed: boolean;
  setIsSidebarCollapsed: (collapsed: boolean) => void;
  toggleSidebar: () => void;

  // Search & Filter
  searchQuery: string;
  setSearchQuery: (q: string) => void;
  searchFilter: SearchFilterType;
  setSearchFilter: (f: SearchFilterType) => void;
  sortOrder: SortOrder;
  setSortOrder: (s: SortOrder) => void;

  // Quick Access
  isQuickAccessOpen: boolean;
  setIsQuickAccessOpen: (open: boolean) => void;
  openQuickAccess: () => void;
  closeQuickAccess: () => void;

  // Data
  clipboardItems: ClipboardEntry[];
  screenshotItems: ScreenshotEntry[];
  unifiedHistory: HistoryItem[];
  settings: AppSettings;
  storageStats: StorageStats | null;
  clipboardDiagnostics: ClipboardDiagnostics | null;
  monitorStatus: ClipboardMonitorStatus | null;
  isLoading: boolean;

  // Actions
  refreshData: () => Promise<void>;
  copyItem: (item: HistoryItem) => Promise<boolean>;
  togglePin: (item: HistoryItem) => Promise<void>;
  toggleFavorite: (item: HistoryItem) => Promise<void>;
  deleteItem: (item: HistoryItem) => Promise<boolean>;
  clearClipboardHistory: () => Promise<void>;
  captureScreenshot: (type: CaptureType) => Promise<void>;
  exportScreenshot: (id: string) => Promise<string | null>;
  regionCaptureSource: ScreenshotEntry | null;
  cancelRegionCapture: () => Promise<void>;
  confirmRegionCapture: (region: ScreenshotRegion) => Promise<void>;
  updateSettings: (newSettings: Partial<AppSettings>) => Promise<void>;
  resetSettings: () => Promise<void>;
  toggleMonitoring: () => Promise<void>;
  setMonitoringEnabled: (enabled: boolean) => Promise<void>;
  refreshClipboardStatus: () => Promise<void>;
  captureClipboardNow: () => Promise<void>;
}

const AppContext = createContext<AppContextValue | null>(null);

export const AppProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const toast = useToast();
  const showError = toast.error;

  const [activeSection, setActiveSection] = useState<NavigationSection>('all');
  const [selectedItem, setSelectedItem] = useState<HistoryItem | null>(null);
  const [isPreviewVisible, setIsPreviewVisible] = useState(true);
  const [isSidebarCollapsed, setIsSidebarCollapsed] = useState(false);

  const [searchQuery, setSearchQuery] = useState('');
  const [searchFilter, setSearchFilter] = useState<SearchFilterType>('all');
  const [sortOrder, setSortOrder] = useState<SortOrder>('newest');

  const [isQuickAccessOpen, setIsQuickAccessOpen] = useState(false);

  const [clipboardItems, setClipboardItems] = useState<ClipboardEntry[]>([]);
  const [screenshotItems, setScreenshotItems] = useState<ScreenshotEntry[]>([]);
  const [regionCaptureSource, setRegionCaptureSource] = useState<ScreenshotEntry | null>(null);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [storageStats, setStorageStats] = useState<StorageStats | null>(null);
  const [clipboardDiagnostics, setClipboardDiagnostics] =
    useState<ClipboardDiagnostics | null>(null);
  const [monitorStatus, setMonitorStatus] = useState<ClipboardMonitorStatus | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const didApplyDefaultView = useRef(false);
  const clipboardEventVersion = useRef(0);

  const refreshData = useCallback(async () => {
    const clipboardVersionBefore = clipboardEventVersion.current;
    const [clips, shots, currentSettings, stats] = await Promise.allSettled([
      clipboardService.getHistory(),
      screenshotService.getScreenshots(),
      settingsService.getSettings(),
      storageService.getStorageUsage(),
    ]);

    if (clips.status === 'fulfilled') {
      const fetched = clips.value;
      setClipboardItems((previous) =>
        clipboardEventVersion.current === clipboardVersionBefore
          ? fetched
          : mergeClipboardHistory(previous, fetched)
      );
    } else console.error('[LucidClip] Failed to load clipboard history', clips.reason);

    if (shots.status === 'fulfilled') setScreenshotItems(shots.value);
    else console.error('[LucidClip] Failed to load screenshots', shots.reason);

    if (currentSettings.status === 'fulfilled') setSettings(currentSettings.value);
    else console.error('[LucidClip] Failed to load settings', currentSettings.reason);

    if (stats.status === 'fulfilled') setStorageStats(stats.value);
    else console.error('[LucidClip] Failed to load storage statistics', stats.reason);

    if ([clips, shots, currentSettings, stats].some((result) => result.status === 'rejected')) {
      showError('Some local data could not be loaded.');
    }

    setIsLoading(false);
  }, [showError]);

  const refreshClipboardStatus = useCallback(async () => {
    const [diagnostics, status] = await Promise.allSettled([
      clipboardService.getDiagnostics(),
      clipboardService.getMonitorStatus(),
    ]);

    if (diagnostics.status === 'fulfilled') setClipboardDiagnostics(diagnostics.value);
    else console.error('[LucidClip] Failed to load clipboard diagnostics', diagnostics.reason);

    if (status.status === 'fulfilled') setMonitorStatus(status.value);
    else console.error('[LucidClip] Failed to load monitor status', status.reason);
  }, []);

  useEffect(() => {
    if (isLoading || didApplyDefaultView.current) return;
    didApplyDefaultView.current = true;
    setActiveSection(settings.general.defaultView);
  }, [isLoading, settings.general.defaultView]);

  useEffect(() => {
    let cancelled = false;
    const disposers: Array<() => void> = [];

    const setup = async () => {
      if (isTauri()) {
        try {
          const disposeCapture = await listen<unknown>(CLIPBOARD_EVENT_NAME, (event) => {
            const dto: DbClipboardDto | null = validateClipboardEventPayload(event.payload);
            if (!dto) {
              console.warn('[LucidClip] Ignored malformed clipboard event payload');
              return;
            }

            const entry = mapClipboardDtoToEntry(dto);
            clipboardEventVersion.current += 1;
            setClipboardItems((previous) => mergeClipboardEntry(previous, entry));
            setSelectedItem((previous) =>
              previous?.kind === 'clipboard' && previous.id === entry.id
                ? { kind: 'clipboard', ...entry }
                : previous
            );
            void storageService
              .getStorageUsage()
              .then(setStorageStats)
              .catch((err) =>
                console.error('[LucidClip] Failed to refresh storage after capture', err)
              );
            void refreshClipboardStatus();
          });

          if (cancelled) {
            disposeCapture();
            return;
          }
          disposers.push(disposeCapture);

          const disposeStatus = await listen<ClipboardMonitorStatus>(
            CLIPBOARD_STATUS_EVENT_NAME,
            (event) => setMonitorStatus(event.payload)
          );

          if (cancelled) {
            disposeStatus();
            return;
          }
          disposers.push(disposeStatus);
        } catch (err) {
          console.error('[LucidClip] Failed to subscribe to clipboard events', err);
        }
      }

      if (cancelled) return;
      await refreshData();
      await refreshClipboardStatus();
    };

    void setup().catch((err) => {
      console.error('[LucidClip] Failed to load application data', err);
    });

    return () => {
      cancelled = true;
      disposers.forEach((dispose) => dispose());
    };
  }, [refreshData, refreshClipboardStatus]);

  const togglePreview = () => setIsPreviewVisible((prev) => !prev);
  const toggleSidebar = () => setIsSidebarCollapsed((prev) => !prev);
  const openQuickAccess = () => setIsQuickAccessOpen(true);
  const closeQuickAccess = () => setIsQuickAccessOpen(false);

  const reportActionError = (action: string, err: unknown) => {
    console.error(`[LucidClip] ${action} failed`, err);
    const detail =
      err instanceof Error
        ? err.message
        : typeof err === 'string'
        ? err
        : 'Please check application status and try again.';
    toast.error(`${action} failed: ${detail}`);
  };

  const copyItem = async (item: HistoryItem): Promise<boolean> => {
    try {
      if (item.kind === 'clipboard') {
        const success = await clipboardService.copyEntryById(item.id);
        if (success) {
          setClipboardItems((prev) =>
            prev.map((c) =>
              c.id === item.id
                ? { ...c, usageCount: (c.usageCount ?? 0) + 1 }
                : c
            )
          );
          toast.success('Copied to clipboard.');
        } else {
          toast.error('Failed to copy to clipboard.');
        }
        return success;
      }

      const success = await screenshotService.copyImageToClipboard(item.id);
      if (success) {
        toast.success('Screenshot copied to clipboard.');
      } else {
        toast.error('Failed to copy screenshot to clipboard.');
      }
      return success;
    } catch (err) {
      reportActionError('Copy', err);
      return false;
    }
  };

  const togglePin = async (item: HistoryItem) => {
    try {
      if (item.kind === 'clipboard') {
        const updated = await clipboardService.togglePin(item.id);
        setClipboardItems((prev) => prev.map((c) => (c.id === updated.id ? updated : c)));
        if (selectedItem?.id === updated.id) {
          setSelectedItem({ kind: 'clipboard', ...updated });
        }
        toast.info(updated.isPinned ? 'Item pinned.' : 'Item unpinned.');
      } else {
        const updated = await screenshotService.togglePin(item.id);
        setScreenshotItems((prev) => prev.map((s) => (s.id === updated.id ? updated : s)));
        if (selectedItem?.id === updated.id) {
          setSelectedItem({ kind: 'screenshot', ...updated });
        }
        toast.info(updated.isPinned ? 'Screenshot pinned.' : 'Screenshot unpinned.');
      }
    } catch (err) {
      reportActionError('Pin update', err);
    }
  };

  const toggleFavorite = async (item: HistoryItem) => {
    try {
      if (item.kind === 'clipboard') {
        const updated = await clipboardService.toggleFavorite(item.id);
        setClipboardItems((prev) => prev.map((c) => (c.id === updated.id ? updated : c)));
        if (selectedItem?.id === updated.id) {
          setSelectedItem({ kind: 'clipboard', ...updated });
        }
        toast.info(updated.isFavorite ? 'Added to favorites.' : 'Removed from favorites.');
      } else {
        const updated = await screenshotService.toggleFavorite(item.id);
        setScreenshotItems((prev) => prev.map((s) => (s.id === updated.id ? updated : s)));
        if (selectedItem?.id === updated.id) {
          setSelectedItem({ kind: 'screenshot', ...updated });
        }
        toast.info(updated.isFavorite ? 'Added to favorites.' : 'Removed from favorites.');
      }
    } catch (err) {
      reportActionError('Favorite update', err);
    }
  };

  const deleteItem = async (item: HistoryItem): Promise<boolean> => {
    try {
      if (item.kind === 'clipboard') {
        const success = await clipboardService.deleteEntry(item.id);
        if (success) {
          setClipboardItems((prev) => prev.filter((c) => c.id !== item.id));
          if (selectedItem?.kind === 'clipboard' && selectedItem.id === item.id) {
            setSelectedItem(null);
          }
          void storageService
            .getStorageUsage()
            .then(setStorageStats)
            .catch((err) =>
              console.error('[LucidClip] Failed to refresh storage after delete', err)
            );
          toast.info('Item deleted.');
        } else {
          toast.error('Failed to delete item.');
        }
        return success;
      }

      const success = await screenshotService.deleteScreenshot(item.id);
      if (success) {
        setScreenshotItems((prev) => prev.filter((s) => s.id !== item.id));
        if (selectedItem?.kind === 'screenshot' && selectedItem.id === item.id) {
          setSelectedItem(null);
        }
        void storageService
          .getStorageUsage()
          .then(setStorageStats)
          .catch((err) =>
            console.error('[LucidClip] Failed to refresh storage after screenshot delete', err)
          );
        toast.info('Screenshot deleted.');
      } else {
        toast.error('Failed to delete screenshot.');
      }
      return success;
    } catch (err) {
      reportActionError('Delete', err);
      return false;
    }
  };

  const clearClipboardHistory = async () => {
    try {
      await clipboardService.clearHistory();
      const updated = await clipboardService.getHistory();
      setClipboardItems(updated);
      if (
        selectedItem?.kind === 'clipboard' &&
        !selectedItem.isPinned &&
        !selectedItem.isFavorite
      ) {
        setSelectedItem(null);
      }
      toast.info('Clipboard history cleared (pinned and favorites preserved).');
    } catch (err) {
      reportActionError('Clear clipboard history', err);
    }
  };

  const captureScreenshot = async (type: CaptureType) => {
    try {
      if (type === 'region') {
        const source = await screenshotService.beginRegionCapture();
        setRegionCaptureSource(source);
        return;
      }

      const shot = await screenshotService.captureScreen(type);
      setScreenshotItems((prev) => [shot, ...prev]);
      setSelectedItem({ kind: 'screenshot', ...shot });
      toast.success('Screenshot saved.');
    } catch (err) {
      reportActionError('Screenshot capture', err);
      throw err;
    }
  };

  const exportScreenshot = async (id: string): Promise<string | null> => {
    try {
      const destination = await screenshotService.exportScreenshot(id);
      toast.success(`Screenshot exported to ${destination}`);
      return destination;
    } catch (err) {
      reportActionError('Export screenshot', err);
      return null;
    }
  };

  const cancelRegionCapture = async () => {
    const source = regionCaptureSource;
    setRegionCaptureSource(null);
    if (!source) return;

    try {
      await screenshotService.deleteScreenshot(source.id);
    } catch (err) {
      console.error('[LucidClip] Failed to discard region capture source', err);
    }
  };

  const confirmRegionCapture = async (region: ScreenshotRegion) => {
    const source = regionCaptureSource;
    if (!source) return;

    try {
      const shot = await screenshotService.cropScreenshot(source.id, region, true);
      setScreenshotItems((prev) => [
        shot,
        ...prev.filter((item) => item.id !== source.id),
      ]);
      setRegionCaptureSource(null);
      setSelectedItem({ kind: 'screenshot', ...shot });
      toast.success('Region screenshot saved.');
    } catch (err) {
      reportActionError('Region capture', err);
      throw err;
    }
  };

  const updateSettings = async (partial: Partial<AppSettings>) => {
    try {
      const updated = await settingsService.updateSettings(partial);
      setSettings(updated);

      if (partial.shortcuts?.historyPopup && isTauri()) {
        import('@tauri-apps/api/core')
          .then(({ invoke }) => {
            invoke('update_global_shortcut', { shortcut: partial.shortcuts!.historyPopup }).catch(
              (err) => {
                console.warn('[LucidClip] Failed to update global shortcut:', err);
              }
            );
          })
          .catch(() => {});
      }

      toast.info('Settings saved.');
    } catch (err) {
      reportActionError('Save settings', err);
    }
  };

  const resetSettings = async () => {
    try {
      const reset = await settingsService.resetToDefaults();
      setSettings(reset);
      const enabled = reset.clipboard.monitoringEnabled && !reset.privacy.pauseMonitoring;
      setMonitorStatus(await clipboardService.setMonitoringEnabled(enabled));
      toast.info('Settings reset to defaults.');
    } catch (err) {
      reportActionError('Reset settings', err);
    }
  };

  const setMonitoringEnabled = async (enabled: boolean) => {
    try {
      // Keep the persisted settings cache in sync before asking the backend to
      // report status, otherwise a later full settings write could restore the
      // previous monitoring flag from a stale cache.
      const updated = await settingsService.updateSettings({
        clipboard: { ...settings.clipboard, monitoringEnabled: enabled },
        privacy: { ...settings.privacy, pauseMonitoring: !enabled },
      });
      setSettings(updated);

      const status = await clipboardService.setMonitoringEnabled(enabled);
      setMonitorStatus(status);

      toast.info(enabled ? 'Monitoring active.' : 'Monitoring paused.');
    } catch (err) {
      reportActionError('Monitoring update', err);
    }
  };

  const toggleMonitoring = async () => {
    const isCurrentlyEnabled = monitorStatus
      ? monitorStatus.running && !monitorStatus.paused
      : settings.clipboard.monitoringEnabled && !settings.privacy.pauseMonitoring;
    await setMonitoringEnabled(!isCurrentlyEnabled);
  };

  const captureClipboardNow = async () => {
    try {
      const entry = await clipboardService.captureNow();
      if (entry) {
        setClipboardItems((previous) => mergeClipboardEntry(previous, entry));
        setSelectedItem({ kind: 'clipboard', ...entry });
        toast.success('Clipboard captured.');
      } else {
        toast.info('Nothing new to capture right now.');
      }
      await refreshClipboardStatus();
    } catch (err) {
      reportActionError('Capture clipboard', err);
    }
  };

  const unifiedHistory: HistoryItem[] = [
    ...clipboardItems.map((c) => ({ kind: 'clipboard' as const, ...c })),
    ...screenshotItems.map((s) => ({ kind: 'screenshot' as const, ...s })),
  ].sort((a, b) => {
    const delta = new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime();
    return delta !== 0 ? delta : b.id.localeCompare(a.id);
  });

  return (
    <AppContext.Provider
      value={{
        activeSection,
        setActiveSection,
        selectedItem,
        setSelectedItem,
        isPreviewVisible,
        setIsPreviewVisible,
        togglePreview,
        isSidebarCollapsed,
        setIsSidebarCollapsed,
        toggleSidebar,
        searchQuery,
        setSearchQuery,
        searchFilter,
        setSearchFilter,
        sortOrder,
        setSortOrder,
        isQuickAccessOpen,
        setIsQuickAccessOpen,
        openQuickAccess,
        closeQuickAccess,
        clipboardItems,
        screenshotItems,
        unifiedHistory,
        settings,
        storageStats,
        clipboardDiagnostics,
        monitorStatus,
        isLoading,
        refreshData,
        copyItem,
        togglePin,
        toggleFavorite,
        deleteItem,
        clearClipboardHistory,
        captureScreenshot,
        exportScreenshot,
        regionCaptureSource,
        cancelRegionCapture,
        confirmRegionCapture,
        updateSettings,
        resetSettings,
        toggleMonitoring,
        setMonitoringEnabled,
        refreshClipboardStatus,
        captureClipboardNow,
      }}
    >
      {children}
    </AppContext.Provider>
  );
};

export function useApp(): AppContextValue {
  const context = useContext(AppContext);
  if (!context) {
    throw new Error('useApp must be used within an AppProvider');
  }
  return context;
}

