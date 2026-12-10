import { readonly, ref, watch, type Ref } from 'vue';

const MINUTE = 60_000;

function minuteBoundary(ms: number) {
  return Math.floor(ms / MINUTE) * MINUTE + MINUTE;
}

/**
 * 列表分组与排序只需在结构边界变化：跨分钟、跨日或条目到达/过期。
 * 秒级时钟仍驱动条目文案，但不触发整表重排。
 */
export function useStructureClock(now: Ref<number>, boundary?: () => number) {
  const structureNow = ref(now.value);
  const safeBoundary = () => {
    const value = boundary?.();
    return Number.isFinite(value) ? (value as number) : Number.POSITIVE_INFINITY;
  };
  let nextAt = Math.min(minuteBoundary(structureNow.value), safeBoundary());
  const refresh = () => {
    structureNow.value = now.value;
    nextAt = Math.min(minuteBoundary(structureNow.value), safeBoundary());
  };
  let offset = new Date(now.value).getTimezoneOffset();
  watch(now, (value, previous) => {
    const currentOffset = new Date(value).getTimezoneOffset();
    if (value >= nextAt || value < previous || currentOffset !== offset) refresh();
    offset = currentOffset;
  });
  return { structureNow: readonly(structureNow), refresh };
}
