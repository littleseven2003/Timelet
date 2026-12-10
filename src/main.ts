import { createApp } from 'vue';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { i18n } from './i18n';
import { markPanelWindow } from './utils/appActivity';
import './style.css';

type WindowKind = 'panel' | 'config' | 'main';

// 按 URL 参数或窗口标签区分视图：面板、配置窗口与主视图
function resolveWindowKind(): WindowKind {
  const param = new URLSearchParams(window.location.search).get('window');
  if (param === 'panel' || param === 'config') return param;

  try {
    const label = getCurrentWindow().label;
    if (label === 'panel' || label === 'config') return label;
  } catch {
    // 纯浏览器环境无窗口内部对象，走默认视图
  }
  return 'main';
}

// 窗口入口按需拆包：面板只下载面板代码，主窗口只下载配置窗口代码。
async function bootstrap() {
  const kind = resolveWindowKind();
  if (kind === 'panel') markPanelWindow();
  if (kind === 'config') document.documentElement.dataset.window = 'config';
  const { default: root } = await (kind === 'panel'
    ? import('./CountdownPanel.vue')
    : kind === 'config'
      ? import('./ConfigWindow.vue')
      : import('./App.vue'));
  createApp(root).use(i18n).mount('#app');
}

void bootstrap();
