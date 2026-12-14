import { ref, type Ref } from 'vue';
import { getVersion } from '@tauri-apps/api/app';
import {
  checkForUpdates,
  downloadUpdate,
  installUpdate,
  type MirrorInfo,
  type UpdateCheckResult,
  type UpdateInfo,
} from '../api/updater';

export interface DownloadState {
  downloadedBytes: number;
  totalBytes: number;
}

// 更新状态在窗口内共享：启动静默检查与设置页共用同一份结果，
// 避免重复请求，也避免两处显示不同版本。
const result = ref<UpdateCheckResult | null>(null);
const currentVersion = ref<string | null>(null);
const mirror = ref<MirrorInfo | null>(null);
const update = ref<UpdateInfo | null>(null);
const hasChecked = ref(false);
const checking = ref(false);
const checkError = ref('');

const progress = ref<DownloadState | null>(null);
const stagedVersion = ref<string | null>(null);
const downloading = ref(false);
const downloadError = ref('');

const installing = ref(false);
const installed = ref(false);
const installError = ref('');

let checkGeneration = 0;
let downloadGeneration = 0;

export interface UpdaterState {
  result: Ref<UpdateCheckResult | null>;
  currentVersion: Ref<string | null>;
  mirror: Ref<MirrorInfo | null>;
  update: Ref<UpdateInfo | null>;
  hasChecked: Ref<boolean>;
  checking: Ref<boolean>;
  checkError: Ref<string>;
  progress: Ref<DownloadState | null>;
  stagedVersion: Ref<string | null>;
  downloading: Ref<boolean>;
  downloadError: Ref<string>;
  installing: Ref<boolean>;
  installed: Ref<boolean>;
  installError: Ref<string>;
  check: (automatic?: boolean) => Promise<UpdateCheckResult | null>;
  download: () => Promise<void>;
  install: () => Promise<void>;
  loadCurrentVersion: () => Promise<void>;
  reset: () => void;
}

async function loadCurrentVersion(): Promise<void> {
  if (currentVersion.value) return;
  const version = await getVersion().catch(() => null);
  currentVersion.value ??= version;
}

async function check(automatic = false): Promise<UpdateCheckResult | null> {
  if (checking.value || downloading.value || installing.value) return null;
  const token = ++checkGeneration;
  checking.value = true;
  if (!automatic) checkError.value = '';
  try {
    const next = await checkForUpdates(automatic);
    if (token !== checkGeneration) return null;
    checkError.value = '';
    const changed = update.value?.version !== next.update?.version;
    result.value = next;
    currentVersion.value = next.currentVersion;
    mirror.value = next.mirror;
    update.value = next.update;
    hasChecked.value = true;
    if (!automatic || changed) {
      downloadError.value = '';
      installError.value = '';
      installed.value = false;
    }
    if (stagedVersion.value && next.update?.version !== stagedVersion.value) {
      stagedVersion.value = null;
      progress.value = null;
    }
    return next;
  } catch (cause) {
    if (!automatic && token === checkGeneration) checkError.value = String(cause);
    return null;
  } finally {
    if (token === checkGeneration) checking.value = false;
  }
}

async function download(): Promise<void> {
  const target = update.value;
  if (!target || downloading.value || installing.value) return;
  const token = ++downloadGeneration;
  downloading.value = true;
  downloadError.value = '';
  progress.value = { downloadedBytes: 0, totalBytes: 0 };
  try {
    await downloadUpdate(target.version, (next) => {
      if (token !== downloadGeneration) return;
      progress.value = {
        downloadedBytes: Math.max(0, Number(next.downloadedBytes) || 0),
        totalBytes: Math.max(0, Number(next.totalBytes) || 0),
      };
    });
    if (token !== downloadGeneration) return;
    stagedVersion.value = target.version;
  } catch (cause) {
    if (token === downloadGeneration) {
      downloadError.value = String(cause);
      progress.value = null;
    }
  } finally {
    if (token === downloadGeneration) downloading.value = false;
  }
}

async function install(): Promise<void> {
  const version = stagedVersion.value;
  if (!version || installing.value || downloading.value) return;
  installing.value = true;
  installError.value = '';
  try {
    await installUpdate(version);
    installed.value = true;
  } catch (cause) {
    installError.value = String(cause);
  } finally {
    installing.value = false;
  }
}

/** 通道 / 更新源变化后丢弃旧结果，等待用户重新检查 */
function reset() {
  checkGeneration++;
  downloadGeneration++;
  result.value = null;
  mirror.value = null;
  update.value = null;
  hasChecked.value = false;
  checking.value = false;
  checkError.value = '';
  progress.value = null;
  stagedVersion.value = null;
  downloading.value = false;
  downloadError.value = '';
  installing.value = false;
  installed.value = false;
  installError.value = '';
}

export function useUpdater(): UpdaterState {
  return {
    result,
    currentVersion,
    mirror,
    update,
    hasChecked,
    checking,
    checkError,
    progress,
    stagedVersion,
    downloading,
    downloadError,
    installing,
    installed,
    installError,
    check,
    download,
    install,
    loadCurrentVersion,
    reset,
  };
}
