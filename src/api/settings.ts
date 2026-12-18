import { invoke } from '@tauri-apps/api/core';
import type { Locale } from '../i18n';

export type Language = 'system' | Locale;
export type ThemeMode = 'system' | 'light' | 'dark';

export type TrayDisplay = { mode: 'icon' | 'recent' } | { mode: 'specific'; entryId: string };
export type TrayFallback = 'archived' | 'missing';
export type UpdateChannel = 'stable' | 'beta';
export interface AppSettings {
  /** 开机自启（实际自启项由官方自启插件维护，此处为展示状态） */
  launchAtLogin: boolean;
  /** 仅保留菜单栏 / 系统托盘入口 */
  hideAppIcon: boolean;
  /** 面板是否显示已过期的倒计时条目 */
  showExpired: boolean;
  /** 外观主题：跟随系统 / 浅色 / 深色 */
  theme?: ThemeMode;
  language?: Language | null;
  panelLimit?: number;
  trayDisplay: TrayDisplay;
  trayFallback?: TrayFallback;
  /** 更新通道：稳定版 / 测试版 */
  updateChannel: UpdateChannel;
  /** 是否定期在后台静默检查更新 */
  autoCheckUpdates: boolean;
  /** 仅兼容旧配置，更新器始终自动选源。 */
  updateMirrorMode?: string;
  /** 用户主动忽略的版本 */
  ignoredUpdateVersion: string | null;
}

export const getSettings = () => invoke<AppSettings & { resolvedLanguage: Locale }>('settings_get');

export const saveSettings = (
  settings: AppSettings,
  trayDisplay?: TrayDisplay,
  mutationId?: string,
) => invoke<void>('settings_set', { settings, trayDisplay, mutationId });
