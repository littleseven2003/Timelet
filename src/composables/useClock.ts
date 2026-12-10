import { onMounted, onBeforeUnmount, readonly, ref } from 'vue';
import { isAppActive, onAppActiveChange } from '../utils/appActivity';

const now = ref(Date.now());
let users = 0;
let timer: ReturnType<typeof setInterval> | undefined;
let stopActive: (() => void) | undefined;

const refresh = () => {
  now.value = Date.now();
};

function start() {
  if (timer) return;
  refresh();
  // 秒级时钟只在窗口实际可见时运行，隐藏的快捷面板不唤醒。
  timer = setInterval(refresh, 1000);
}

function stop() {
  if (!timer) return;
  clearInterval(timer);
  timer = undefined;
}

export function useClock() {
  onMounted(() => {
    if (users++ !== 0) return;
    if (isAppActive()) start();
    stopActive = onAppActiveChange((active) => {
      if (active) start();
      else stop();
    });
  });
  onBeforeUnmount(() => {
    if (--users !== 0) return;
    stop();
    stopActive?.();
    stopActive = undefined;
  });
  return readonly(now);
}
