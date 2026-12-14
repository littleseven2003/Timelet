<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';

const modes = ['倒数日', '正数日', '提醒'];
const mode = ref(0);
const started = Date.now();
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
  timer = window.setInterval(() => (now.value = Date.now()), 1000);
});
onUnmounted(() => clearInterval(timer));
</script>
<template>
  <section class="lagoon" aria-label="实时体验 Timelet">
    <div class="demo">
      <h3>实时体验 Timelet</h3>
      <div class="modes">
        <button v-for="(name, i) in modes" :key="name" :aria-pressed="mode === i" @click="mode = i">
          {{ name }}
        </button>
      </div>
      <div :key="mode" class="island">
        <div class="copy">
          <span>近屿 · {{ modes[mode] }}</span>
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
              :stroke-dasharray="progress * 100 + ' 100'"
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
              <b>{{ Math.floor(seconds / 86400) }}</b> 天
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
      <p>
        {{
          [
            '切换上方选项，试试不同的计时方式。',
            '从写下第一篇日记开始，计时一直在继续。',
            '仅在此页演示，不会发送系统通知。',
          ][mode]
        }}
      </p>
    </div>
  </section>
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
.modes {
  display: flex;
  background: var(--focus);
  padding: 4px;
  border-radius: 24px;
  margin: 14px 0;
}
button {
  border-radius: 22px;
  padding: 6px 0;
  font-size: 14px;
  flex: 1;
  color: var(--muted);
}
button[aria-pressed='true'],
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
  font-size: 13px;
}
p {
  margin-top: 14px;
  font-size: 12px;
  text-align: center;
}
@media (prefers-reduced-motion: no-preference) {
  .island {
    animation: rise 0.35s ease-out;
  }
  .lagoon.visible .fill {
    animation: draw 0.9s ease-out;
  }
  .lagoon.visible circle {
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
    stroke-dasharray: 0 100;
  }
}
@keyframes tick {
  from {
    opacity: 0;
    transform: translateY(-3px);
  }
}
</style>
