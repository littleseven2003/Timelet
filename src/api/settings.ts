import { invoke } from '@tauri-apps/api/core';

export type ThemeMode = 'system' | 'light' | 'dark';

export type TrayDisplay = { mode: 'icon' | 'recent' } | { mode: 'specific'; entryId: string };
export type TrayFallback = 'archived' | 'missing';

export interface AppSettings {
  /** 开机自启（实际自启项由官方自启插件维护，此处为展示状态） */
  launchAtLogin: boolean;
  /** 仅保留菜单栏 / 系统托盘入口 */
  hideAppIcon: boolean;
  /** 面板是否显示已过期的倒计时条目 */
  showExpired: boolean;
  /** 外观主题：跟随系统 / 浅色 / 深色 */
  theme?: ThemeMode;
  panelLimit?: number;
  trayDisplay: TrayDisplay;
  trayFallback?: TrayFallback;
}

export const getSettings = () => invoke<AppSettings>('settings_get');

export const saveSettings = (
  settings: AppSettings,
  trayDisplay?: TrayDisplay,
  mutationId?: string,
) => invoke<void>('settings_set', { settings, trayDisplay, mutationId });
