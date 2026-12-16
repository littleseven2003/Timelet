import { createI18n } from 'vue-i18n';
import zhCN from './locales/zh-CN';
import enUS from './locales/en-US';

export type Locale = 'zh-CN' | 'en-US';

export const i18n = createI18n({
  legacy: false,
  locale: globalThis.navigator?.language.toLowerCase().startsWith('zh') ? 'zh-CN' : 'en-US',
  fallbackLocale: 'en-US',
  messages: { 'zh-CN': zhCN, 'en-US': enUS },
});

export function applyLanguage(locale: Locale) {
  i18n.global.locale.value = locale;
  document.documentElement.lang = locale === 'zh-CN' ? 'zh-CN' : 'en';
}
applyLanguage(i18n.global.locale.value);
