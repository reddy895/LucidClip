import { ISettingsService, IStorageService, StorageStats } from '../contracts';
import { AppSettings } from '@/types';
import { clipboardService } from './MockClipboardService';
import { screenshotService } from './MockScreenshotService';

const SETTINGS_STORAGE_KEY = 'lucidclip_app_settings';

export const DEFAULT_SETTINGS: AppSettings = {
  general: {
    launchOnStartup: false,
    minimizeToTray: false,
    theme: 'dark',
    defaultView: 'all',
    popupPosition: 'center',
  },
  clipboard: {
    monitoringEnabled: true,
    maxHistoryItems: 500,
    autoCleanupDays: 30,
    ignoreDuplicates: true,
    captureImages: true,
    excludedApps: ['1Password.exe', 'KeePass.exe', 'Bitwarden.exe', 'KeePassXC.exe'],
    instantPasteEnabled: true,
    pasteOnSelect: true,
  },
  screenshots: {
    saveDirectory: '',
    retentionDays: 60,
    enableOcr: false,
    ocrLanguage: 'en-US',
    thumbnailQuality: 'high',
  },
  shortcuts: {
    historyPopup: 'Ctrl+V+Z',
    quickAccess: 'Ctrl+Shift+Space',
    captureFullscreen: 'PrintScreen',
    captureRegion: 'Ctrl+Shift+S',
    sequenceMode: true,
    sequenceTimeoutMs: 750,
  },
  privacy: {
    pauseMonitoring: false,
    excludePasswordManagers: true,
    autoPurgeSensitive: false,
  },
};

export function cloneDefaultSettings(): AppSettings {
  return {
    general: { ...DEFAULT_SETTINGS.general },
    clipboard: {
      ...DEFAULT_SETTINGS.clipboard,
      excludedApps: [...DEFAULT_SETTINGS.clipboard.excludedApps],
    },
    screenshots: { ...DEFAULT_SETTINGS.screenshots },
    shortcuts: { ...DEFAULT_SETTINGS.shortcuts },
    privacy: { ...DEFAULT_SETTINGS.privacy },
  };
}

export class MockSettingsService implements ISettingsService, IStorageService {
  private settings: AppSettings = cloneDefaultSettings();
  private isLoaded = false;

  private load(): AppSettings {
    if (this.isLoaded) return this.settings;

    try {
      const stored = localStorage.getItem(SETTINGS_STORAGE_KEY);
      if (stored) {
        const parsed = JSON.parse(stored) as Partial<AppSettings>;
        const defaults = cloneDefaultSettings();
        this.settings = {
          general: { ...defaults.general, ...(parsed.general || {}) },
          clipboard: { ...defaults.clipboard, ...(parsed.clipboard || {}) },
          screenshots: { ...defaults.screenshots, ...(parsed.screenshots || {}) },
          shortcuts: { ...defaults.shortcuts, ...(parsed.shortcuts || {}) },
          privacy: { ...defaults.privacy, ...(parsed.privacy || {}) },
        };
        this.isLoaded = true;
        return this.settings;
      }
    } catch (e) {
      console.warn('Failed to parse settings from localStorage', e);
    }

    this.settings = cloneDefaultSettings();
    this.save();
    this.isLoaded = true;
    return this.settings;
  }

  private save(): void {
    try {
      localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(this.settings));
    } catch (e) {
      console.warn('Failed to save settings to localStorage', e);
    }
  }

  async getSettings(): Promise<AppSettings> {
    return Promise.resolve({ ...this.load() });
  }

  async updateSettings(partial: Partial<AppSettings>): Promise<AppSettings> {
    const current = this.load();
    this.settings = {
      general: { ...current.general, ...(partial.general || {}) },
      clipboard: { ...current.clipboard, ...(partial.clipboard || {}) },
      screenshots: { ...current.screenshots, ...(partial.screenshots || {}) },
      shortcuts: { ...current.shortcuts, ...(partial.shortcuts || {}) },
      privacy: { ...current.privacy, ...(partial.privacy || {}) },
    };
    this.save();
    return Promise.resolve({ ...this.settings });
  }

  async resetToDefaults(): Promise<AppSettings> {
    this.settings = cloneDefaultSettings();
    this.save();
    return Promise.resolve({ ...this.settings });
  }

  async getStorageUsage(): Promise<StorageStats> {
    const [clips, shots] = await Promise.all([
      clipboardService.getHistory(),
      screenshotService.getScreenshots(),
    ]);

    const clipBytes = clips.reduce((sum, c) => sum + c.charCount * 2 + 128, 0);
    const shotBytes = shots.reduce((sum, s) => sum + s.fileSizeBytes, 0);

    return Promise.resolve({
      dbSizeBytes: clipBytes,
      screenshotStorageBytes: shotBytes,
      entryCount: clips.length,
      screenshotCount: shots.length,
    });
  }
}

export const settingsService = new MockSettingsService();
export const storageService = settingsService;

