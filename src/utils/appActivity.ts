import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

// 启动、获焦、可见性与原生事件统一入口：每种事件只注册一个底层监听，
// 同步任务按数据域合并，隐藏的快捷面板只记账、不再发 IPC。
type Scope = 'entries' | 'settings' | 'reminders' | 'permission';
type ScopeRequest = Scope | 'all';
type Task = { scope: Scope; run: () => void | Promise<void> };
type ActiveListener = (active: boolean) => void;
type EventHandler = (payload: unknown) => void;

interface EventChannel {
  handlers: Set<EventHandler>;
  ready: Promise<void>;
  stop?: UnlistenFn;
}

const tasks = new Set<Task>();
const activeListeners = new Set<ActiveListener>();
const channels = new Map<string, EventChannel>();
const pending = new Set<Scope>();
const SCOPES: Scope[] = ['entries', 'settings', 'reminders', 'permission'];
const localMutations = new Set<string>();

export function createMutationId() {
  const id = crypto.randomUUID();
  localMutations.add(id);
  if (localMutations.size > 32) {
    const oldest = localMutations.values().next();
    if (!oldest.done) localMutations.delete(oldest.value);
  }
  return id;
}

export function isLocalMutation(id: unknown) {
  return typeof id === 'string' && localMutations.delete(id);
}
const FOCUS_DEDUPE_MS = 500;

let started = false;
let panelWindow = false;
let panelHidden = false;
let documentHidden = typeof document !== 'undefined' && document.hidden;
let active = !panelHidden && !documentHidden;
let scheduled = false;
let flushing = false;
let lastSync = Number.NEGATIVE_INFINITY;

function isActive() {
  return active;
}

function computeActive() {
  // 面板显隐由托盘事件唯一决定；配置窗口跟随 document 可见性。
  return panelWindow ? !panelHidden : !documentHidden;
}

function applyActive() {
  const next = computeActive();
  if (next === active) return;
  active = next;
  for (const listener of [...activeListeners]) listener(active);
  if (active) {
    // 重新显示时只追赶一次，事件期间只记录待同步数据域。
    requestSync('all');
  }
}

function ensureStarted() {
  if (started) return;
  started = true;
  window.addEventListener('focus', onFocus);
  document.addEventListener('visibilitychange', onVisibilityChange);
}

function onFocus() {
  if (!isActive() || scheduled || flushing) return;
  // 启动或隐藏后取消会在同一时刻触发 focus 与 visibilitychange。
  if (performance.now() - lastSync < FOCUS_DEDUPE_MS) return;
  requestSync('all');
}

function onVisibilityChange() {
  documentHidden = document.hidden;
  applyActive();
}

/**
 * 标记某个数据域需要同步。可见时合并到一次微任务执行；
 * 隐藏时仅记录，待重新显示时由 applyActive 统一追赶。
 */
export function requestSync(scope: ScopeRequest = 'all') {
  for (const item of scope === 'all' ? SCOPES : [scope]) pending.add(item);
  if (!isActive()) return;
  if (scheduled) return;
  scheduled = true;
  queueMicrotask(() => {
    scheduled = false;
    void flush();
  });
}

async function flush() {
  if (flushing) return;
  flushing = true;
  try {
    while (isActive() && pending.size) {
      const scopes = new Set(pending);
      pending.clear();
      const targets = [...tasks].filter((task) => scopes.has(task.scope));
      if (!targets.length) continue;
      await Promise.allSettled(targets.map((task) => Promise.resolve().then(task.run)));
    }
    lastSync = performance.now();
  } finally {
    flushing = false;
  }
}

/** 注册一个数据域同步任务；返回移除函数。 */
export function registerSyncTask(scope: Scope, task: () => void | Promise<void>) {
  const entry = { scope, run: task };
  tasks.add(entry);
  ensureStarted();
  requestSync(scope);
  return () => {
    tasks.delete(entry);
  };
}

/** 订阅窗口/面板可见性，回调只在隐藏与恢复之间切换时触发。 */
export function onAppActiveChange(listener: ActiveListener) {
  activeListeners.add(listener);
  return () => {
    activeListeners.delete(listener);
  };
}

export function isAppActive() {
  return isActive();
}

/**
 * 复用同名原生事件监听：多个组合式函数订阅同一事件时只调用一次 listen。
 * 返回的 ready 用于把底层监听失败反馈到各自的错误状态。
 */
export function subscribeNativeEvent(name: string, handler: EventHandler) {
  ensureStarted();
  let channel = channels.get(name);
  if (!channel) {
    channel = { handlers: new Set<EventHandler>(), ready: Promise.resolve() };
    const created = channel;
    created.ready = new Promise<void>((resolve, reject) => {
      listen(name, (event) => {
        for (const listener of [...created.handlers]) listener(event.payload);
      })
        .then((stop) => {
          if (channels.get(name) !== created || !created.handlers.size) {
            stop();
            if (channels.get(name) === created) channels.delete(name);
          } else created.stop = stop;
          resolve();
        })
        .catch((cause) => {
          // 监听注册失败时移除通道，后续重试可以重新 listen。
          if (channels.get(name) === created) channels.delete(name);
          reject(cause);
        });
    });
    channels.set(name, created);
  }
  const subscribed = channel;
  subscribed.handlers.add(handler);
  let stopped = false;
  return {
    ready: subscribed.ready,
    stop: () => {
      if (stopped) return;
      stopped = true;
      subscribed.handlers.delete(handler);
      if (!subscribed.handlers.size) {
        subscribed.stop?.();
        if (channels.get(name) === subscribed) channels.delete(name);
      }
    },
  };
}

/** 面板窗口启动时先按隐藏处理，首次显示由 tray 事件恢复。 */
export function markPanelWindow() {
  if (panelWindow) return;
  panelWindow = true;
  panelHidden = true;
  applyActive();
  let visibilityEvents = 0;
  void listen<boolean>('panel-visibility', (event) => {
    visibilityEvents++;
    panelHidden = !event.payload;
    applyActive();
  })
    .then(async () => {
      const before = visibilityEvents;
      const visible = await getCurrentWindow()
        .isVisible()
        .catch(() => undefined);
      if (typeof visible === 'boolean' && before === visibilityEvents) {
        panelHidden = !visible;
        applyActive();
      }
    })
    .catch(() => {
      // 开发环境缺少原生事件时仍可通过 document 可见性运行。
      panelWindow = false;
      applyActive();
    });
}
