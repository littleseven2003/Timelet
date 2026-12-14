<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';

const props = defineProps<{ compact?: boolean; started: number }>();
const started = props.started;
const scenes = [
  ['旅行倒数', '近屿', '把出发日设为「近屿」，每次打开快捷面板，第一眼就能看到还要等多久。'],
  ['每天坚持', '正数日', '从写下第一篇航海日记那天算起，看看这段习惯已经陪了你多久。'],
  ['按时提醒', '稍后与暂停', '在 Mac 上，开会时可以暂停全部提醒。试试让还书提醒晚十分钟再来。'],
  [
    '换机无忧',
    '备份与更新',
    '把条目和设置导出为 JSON，在新电脑上预览、合并。打开主窗口还能自动检查更新。',
  ],
];
const mode = ref(0);
const exported = ref(false);
const card = ref<HTMLElement>();
const seen = ref(false);

const count = ref(0);
const motion = matchMedia('(prefers-reduced-motion: no-preference)');
let observer: IntersectionObserver | undefined;
let frame = 0;
function countUp() {
  cancelAnimationFrame(frame);
  if (!motion.matches || mode.value > 1) {
    count.value = days.value;
    return;
  }
  const start = performance.now();
  function step(t: number) {
    const fraction = Math.min(1, Math.max(0, t - start) / 900);
    count.value = Math.round(days.value * (1 - (1 - fraction) ** 3));
    if (fraction < 1) frame = requestAnimationFrame(step);
  }
  frame = requestAnimationFrame(step);
}
watch([seen, mode], countUp);

const now = ref(started);
const hour = 3600000;
const day = 24 * hour;
const departure = started + 12 * day + 8 * hour;
const journal = started - 38 * day - 3 * hour;
const snoozedUntil = ref(0);
const done = ref(false);
const snoozed = computed(() => snoozedUntil.value > now.value);
const seconds = computed(() =>
  Math.floor(Math.abs(mode.value === 1 ? now.value - journal : departure - now.value) / 1000),
);
const days = computed(() => Math.floor(seconds.value / 86400));
const clock = computed(() =>
  [3600, 60, 1]
    .map((unit, i) => String(Math.floor(seconds.value / unit) % (i ? 60 : 24)).padStart(2, '0'))
    .join(':'),
);
const progress = computed(() => Math.min(1, 1 - (departure - now.value) / (30 * day)));
const date = (time: number) =>
  new Date(time).toLocaleDateString('zh-CN', { month: 'long', day: 'numeric' });
const status = computed(() =>
  done.value
    ? '已完成'
    : snoozed.value
      ? new Date(snoozedUntil.value).toLocaleTimeString('zh-CN', {
          hour: '2-digit',
          minute: '2-digit',
        }) + ' 再提醒'
      : '到时间了',
);
let timer: number;
onMounted(() => {
  if ('IntersectionObserver' in window && card.value) {
    observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.intersectionRatio >= 0.35)) {
          seen.value = true;
          observer?.disconnect();
        }
      },
      { threshold: 0.35 },
    );
    observer.observe(card.value);
  } else seen.value = true;
  motion.addEventListener('change', countUp);
  timer = window.setInterval(() => (now.value = Date.now()), 1000);
});
onUnmounted(() => {
  clearInterval(timer);
  observer?.disconnect();
  cancelAnimationFrame(frame);
  motion.removeEventListener('change', countUp);
});
watch(days, (value) => (count.value = value));
</script>
<template>
  <div :class="[compact ? 'float-card' : 'story', { seen }]">
    <div v-if="!compact">
      <h2>你想记住哪一天？</h2>
      <div class="modes" :style="{ '--selected': mode }">
        <button
          v-for="([title, tag], i) in scenes"
          :key="title"
          :aria-pressed="mode === i"
          @click="mode = i"
        >
          {{ title }}<span>{{ tag }}</span>
        </button>
      </div>
    </div>
    <div ref="card" :class="{ lagoon: !compact }" :data-mode="mode">
      <div :key="mode" class="demo">
        <h3 v-if="!compact">时屿 <span>互动演示</span></h3>
        <div v-if="mode === 3" class="backup">
          <strong>备份与恢复</strong>
          <p role="status">
            {{ exported ? 'Timelet.json · 3 条记录和设置' : '海岛旅行、航海日记、归还图书' }}
          </p>
          <button @click="exported = !exported">
            {{ exported ? '重新体验' : '模拟导出数据 ↓' }}
          </button>
        </div>
        <div v-else class="island">
          <div class="copy">
            <span>{{ mode === 0 ? '近屿 · ' : '' }}{{ ['倒数日', '正数日', '提醒'][mode] }}</span>
            <strong>{{ ['海岛旅行', '航海日记', '归还图书'][mode] }}</strong>
            <span v-if="mode !== 2">{{
              mode === 0 ? date(departure) + ' 出发' : date(journal) + ' 开始'
            }}</span>
            <span v-else role="status">{{ status }}</span>
          </div>
          <div v-if="mode !== 2" class="dial">
            <svg v-if="mode === 0" viewBox="0 0 144 134" aria-hidden="true">
              <path d="M31.1 103.9 A55 55 0 1 1 108.9 103.9" stroke="var(--edge)" />
              <path
                class="fill"
                d="M31.1 103.9 A55 55 0 1 1 108.9 103.9"
                pathLength="100"
                stroke-dasharray="100"
                :stroke-dashoffset="100 - progress * 100"
              />
              <circle
                cx="15"
                cy="65"
                r="3.2"
                fill="currentColor"
                :style="{ transform: 'rotate(' + (progress * 270 - 45) + 'deg)' }"
              />
            </svg>
            <div>
              <span>{{ mode === 1 || now >= departure ? '已过' : '还有' }}</span>
              <div>
                <b>{{ count }}</b> 天
              </div>
              <time
                ><span v-for="(digit, i) in clock" :key="i + '-' + digit">{{ digit }}</span></time
              >
            </div>
          </div>
          <div v-else class="actions">
            <button v-if="!done" @click="done = true">完成</button>
            <button v-if="!done && !snoozed" @click="snoozedUntil = Date.now() + 600000">
              稍后 10 分钟
            </button>
            <button
              v-else
              @click="
                done = false;
                snoozedUntil = 0;
              "
            >
              重新体验
            </button>
          </div>
        </div>
        <p v-if="!compact" role="status">{{ scenes[mode][2] }}</p>
      </div>
    </div>
  </div>
</template>
<style scoped>
.demo {
  --blue: #216f95;
  --focus: #eaf4f8;
  --island: #d9edf2;
  width: min(100%, 364px);
  background: var(--paper);
  border: 1px solid var(--edge);
  box-shadow: 0 20px 44px var(--shadow);
  padding: 20px 14px 16px;
  border-radius: 22px;
}
.dark .demo {
  --blue: #8bcbed;
  --focus: #1a3542;
  --island: #234653;
}
h3 {
  text-align: center;
  font-size: 17px;
}

.story {
  display: grid;
  grid-template-columns: 40% 55%;
  justify-content: space-between;
}
.modes {
  position: relative;
  display: grid;
  isolation: isolate;
}
.modes:before {
  content: '';
  position: absolute;
  inset: 0 0 75%;
  background: var(--air);
  border-left: 4px solid var(--sea);
  border-radius: 0 16px 16px 0;
  transform: translateY(calc(var(--selected) * 100%));
  transition: transform 0.42s cubic-bezier(0.2, 0.9, 0.3, 1);
  z-index: -1;
}
.modes button {
  border-radius: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  color: var(--muted);
  padding: 19px;
  font-size: 20px;
}
.modes button[aria-pressed='true'] {
  color: var(--sea);
}
.modes span,
h3 span {
  font-size: 14px;
  font-weight: 400;
  color: var(--muted);
}
h3 {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin: 0 4px 15px;
}
.lagoon {
  min-height: 388px;
  background:
    repeating-radial-gradient(
      ellipse at var(--center, 75% 95%),
      transparent 0 34px,
      #ffffff50 35px,
      transparent 36px
    ),
    linear-gradient(140deg, var(--air), var(--water));
}
.lagoon[data-mode='1'] {
  --center: 25% 30%;
}
.lagoon[data-mode='2'] {
  --center: 90% 20%;
}
.lagoon[data-mode='3'] {
  --center: 15% 85%;
}
.lagoon .demo {
  padding: 22px;
  min-height: 305px;
}
.demo p {
  text-align: left;
  font-size: 14px;
}
.float-card {
  position: absolute;
  right: -4%;
  bottom: -8%;
  width: min(292px, 74%);
  text-align: left;
}
.float-card .demo {
  padding: 6px;
  backdrop-filter: blur(18px);
}
.float-card .island {
  min-height: 0;
  border-radius: 16px;
  padding: 4px 14px;
}
.backup {
  display: grid;
  justify-items: start;
  padding: 18px;
  background: var(--focus);
  border-radius: 16px;
  min-height: 152px;
}
.backup p {
  margin: 0;
}
.backup button {
  padding: 6px 14px;
}
button {
  border-radius: 22px;
}
.backup button,
.actions button:first-child {
  background: var(--sea);
  color: var(--bg);
}
.island {
  position: relative;
  display: grid;
  grid-template-columns: 1fr 122px;
  align-items: center;
  min-height: 152px;
  padding: 14px clamp(10px, 1.3vw, 20px);
  border: 1px solid var(--edge);
  border-radius: 14px 14px 26px 14px;
  background: var(--focus);
  overflow: hidden;
  font-size: 12px;
  color: var(--muted);
}
.island::before {
  content: '';
  position: absolute;
  width: 64%;
  height: 65%;
  bottom: -30%;
  right: -6%;
  border-radius: 60% 40% 0 0;
  transform: rotate(-6deg);
  background: var(--island);
  opacity: 0.7;
}
.copy,
.actions {
  position: relative;
  display: grid;
  gap: 5px;
}
strong {
  font-size: 18px;
  color: var(--ink);
}
.dial {
  position: relative;
  display: grid;
  place-items: center;
  text-align: center;
  height: 112px;
  color: var(--blue);
  line-height: 1.2;
}
.dial svg {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  stroke-width: 2.4;
}
circle {
  transform-origin: 70px 65px;
}
b {
  font-size: 29px;
  font-weight: 500;
}
time {
  font:
    12px ui-monospace,
    monospace;
}
time span {
  display: inline-block;
}
.actions button {
  background: var(--paper);
  color: var(--sea);
  min-height: 38px;
  font-size: 13px;
}
p {
  margin-top: 14px;
  font-size: 12px;
  text-align: center;
}
@media (prefers-reduced-motion: no-preference) {
  .float-card {
    animation: bob 4.5s ease-in-out infinite alternate;
  }
  .seen .demo {
    animation: rise 0.35s ease-out;
  }
  .seen .fill {
    animation: draw 0.9s ease-out;
  }
  .seen circle {
    animation: follow 0.9s ease-out;
  }
  time span {
    animation: tick 0.25s ease-out;
  }
}
@keyframes follow {
  from {
    transform: rotate(-45deg);
  }
}
@keyframes draw {
  from {
    stroke-dashoffset: 100;
  }
}
@keyframes tick {
  from {
    opacity: 0;
    transform: translateY(-3px);
  }
}
@keyframes bob {
  to {
    translate: 0 -14px;
  }
}
@media (max-width: 850px) {
  .story {
    grid-template-columns: 1fr;
    gap: 24px;
  }
  .modes {
    grid-template-columns: repeat(4, 1fr);
  }
  .modes:before {
    inset: 0 75% 0 0;
    transform: translateX(calc(var(--selected) * 100%));
    border: 0;
    border-bottom: 3px solid var(--sea);
    border-radius: 10px;
  }
  .modes button {
    display: grid;
    justify-content: center;
    font-size: 14px;
    padding: 10px 0;
  }
  .modes span {
    font-size: 11px;
  }
  .lagoon {
    min-height: 350px;
  }
  .lagoon .demo {
    padding: 14px;
  }
  .float-card {
    right: -2%;
    bottom: -18%;
    width: 242px;
  }
  .float-card .dial {
    height: 98px;
  }
  .island {
    grid-template-columns: 1fr 104px;
  }
}
@media (max-width: 380px) {
  .island {
    grid-template-columns: 1fr 91px;
    padding: 8px;
  }
  .modes button {
    font-size: 12px;
  }
}
</style>
