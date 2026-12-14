<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from 'vue';
import logo from '../src/assets/app-icon.png';
import lightShot from '../docs/images/main-light.png';
import darkShot from '../docs/images/main-dark.png';
import LiveShowcase from './LiveShowcase.vue';
import {
  repo,
  routes,
  platforms,
  download,
  device,
  available,
  fallback,
  refresh,
  type Channel,
} from './releases';

const motion = matchMedia('(prefers-reduced-motion: no-preference)');
function tilt(event: PointerEvent) {
  if (!motion.matches || event.pointerType !== 'mouse') return;
  const frame = event.currentTarget as HTMLElement;
  const rect = frame.getBoundingClientRect();
  frame.style.setProperty('--x', String((event.clientX - rect.left) / rect.width));
  frame.style.setProperty('--y', String((event.clientY - rect.top) / rect.height));
}
let observer: IntersectionObserver | undefined;
onMounted(() => {
  if (!motion.matches || !('IntersectionObserver' in window)) return;
  observer = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      entry.target.classList.add('visible');
      observer?.unobserve(entry.target);
    }
  });
  for (const element of document.querySelectorAll(
    '.items article, #guide li, #faq details, .lagoon',
  )) {
    element.classList.add('reveal');
    observer.observe(element);
  }
});
onUnmounted(() => observer?.disconnect());

const system = matchMedia('(prefers-color-scheme: dark)');
const dark = ref(system.matches);
let manual = false;
system.addEventListener('change', (event) => {
  if (!manual) dark.value = event.matches;
});
function toggle() {
  manual = true;
  dark.value = !dark.value;
}
const links = { download: '下载安装', features: '核心功能', guide: '使用指南', faq: '常见问题' };
const versions = ref({ ...fallback });
const channel = ref<Channel>('stable');
const line = ref(0);
const version = computed(() => versions.value[channel.value]);
void refresh((key, value) => (versions.value[key] = value));
const detect = (arch = '') => device(navigator.userAgent, arch, navigator.maxTouchPoints);
const index = ref(detect());
const hints = (
  navigator as Navigator & {
    userAgentData?: { getHighEntropyValues(keys: string[]): Promise<{ architecture: string }> };
  }
).userAgentData;
hints
  ?.getHighEntropyValues(['architecture'])
  .then((data) => (index.value = detect(data.architecture)))
  .catch(() => {});
const recommended = computed(() => platforms[index.value]);
const primary = computed(() =>
  !recommended.value || available(version.value, index.value) ? channel.value : 'beta',
);
const heroUrl = computed(() =>
  recommended.value
    ? download(versions.value[primary.value], line.value, recommended.value.file)
    : '#download',
);

const features = [
  [
    '倒数日、正数日和提醒',
    '离出发还有 12 天，航海日记写了 38 天，今天下午五点半还书。三件事放在一起看。',
  ],
  ['把最想看的那天设为「近屿」', '点菜单栏或系统托盘里的时屿，快捷面板最上面就是它。'],
  [
    '忙的时候，晚一点再提醒',
    '到点弹出系统通知。在时屿里选 5、10 或 30 分钟后再提醒，开会时也能暂停全部提醒。',
  ],
  [
    '生日每年记一次就够了',
    '只选日期，设为每年重复。生日当天显示「就是今天」，隔天自动开始下一轮倒数。',
  ],
  ['记录留在自己的电脑里', '不用注册。换机前把条目和设置一起导出，到新电脑上再导入。'],
  ['在应用内更新', '测试版支持自动检查更新。下载慢时，可以换一条加速线路。'],
];
const answers = [
  [
    '怎么记下第一件事？',
    '点快捷面板右上角的「＋」，选「倒数日」，写上「海岛旅行」，选出发日期并保存。想记坚持了多久就选「正数日」，想准时收到通知就选「提醒」并设置时间。',
  ],
  [
    '数据存在哪里？',
    '保存在这台电脑的应用数据文件夹里。Mac 上打开访达，选「前往 → 前往文件夹」，输入 ~/Library/Application Support/com.littleseven.timelet/ 即可查看。',
  ],
  [
    '换电脑怎样带走记录？',
    '在旧电脑的「设置 → 备份与恢复」中点「导出数据」。把导出的 JSON 文件复制到新电脑，在同一页点「选择备份…」，预览后选「合并」可保留已有条目。备份内容能直接读取，请妥善保管。',
  ],
  [
    '为什么没收到通知？',
    '先看时屿是否正在运行、提醒是否暂停。打开条目确认「系统通知」已开启，再到「设置 → 提醒与通知」请求通知权限。曾经拒绝过的话，请在系统通知设置中允许 Timelet，并检查专注模式。',
  ],
  [
    '怎样选对安装包？',
    'Mac 点苹果菜单 → 关于本机。芯片写着 Apple M 系列就选 Apple 芯片，处理器写着 Intel 就选 Intel。Windows 打开「设置 → 系统 → 系统信息」，按系统类型选 x64 或 ARM64。',
  ],
];
</script>
<template>
  <div id="top" :class="{ dark }">
    <header>
      <div class="wrap bar">
        <a href="#top" class="brand"><img :src="logo" alt="" width="42" />Timelet · 时屿</a>
        <nav>
          <a v-for="(name, id) in links" :key="id" :href="'#' + id">{{ name }}</a>
        </nav>
        <button class="theme" :aria-label="dark ? '切换到浅色' : '切换到深色'" @click="toggle">
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <g v-if="dark">
              <circle cx="12" cy="12" r="4" />
              <path
                d="M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5"
              />
            </g>
            <path v-else d="M21 14A9 9 0 0 1 10 3a9 9 0 1 0 11 11Z" />
          </svg>
        </button>
        <a class="github" :href="repo">GitHub ↗</a>
      </div>
    </header>
    <main>
      <section class="hero">
        <svg class="waves" viewBox="0 0 1440 320" preserveAspectRatio="none" aria-hidden="true">
          <path
            v-for="n in 25"
            :key="n"
            :style="{ animationDelay: -n * 0.42 + 's' }"
            :d="
              'M-50 ' +
              (45 + n * 8) +
              ' C340 ' +
              (340 + n * 2) +
              ' 580 ' +
              (20 + n * 11) +
              ' 915 ' +
              (132 + n * 5) +
              ' S1370 ' +
              (210 - n * 7) +
              ' 1500 ' +
              (72 + n * 6)
            "
          />
        </svg>
        <div class="wrap intro">
          <div class="pitch">
            <a class="badge" href="#features">实时体验 Timelet ↓</a>
            <h1>重要的日子，<br />抬眼就能看见。</h1>
            <p>时屿住在电脑的菜单栏里，帮你倒数期待的日子，记下坚持的天数，到点提醒你。</p>
            <a class="cta" :href="heroUrl"
              ><svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4" /></svg
              >{{ recommended ? '下载 ' + recommended.name : '下载 Timelet' }}</a
            >
            <a class="more" :href="recommended ? '#download' : '#guide'"
              >{{ recommended ? '所有平台' : '安装指南' }} ↓</a
            >
            <small v-if="recommended"
              >v{{ versions[primary] }} ·
              {{ primary === 'stable' ? '正式版' : '测试版 · 预览构建' }} · 免费开源</small
            >
            <small v-else>适用于 Mac 和 Windows 电脑 · 免费开源</small>
          </div>
          <div
            class="frame"
            @pointermove="tilt"
            @pointerleave="($event.currentTarget as HTMLElement).removeAttribute('style')"
          >
            <div class="shot">
              <img
                :src="lightShot"
                alt="时屿主窗口，海岛旅行倒数、归还图书提醒与航海日记正数日"
                width="1080"
                height="760"
              />
              <img :src="darkShot" alt="" width="1080" height="760" />
            </div>
          </div>
        </div>
      </section>

      <section id="features" class="wrap block">
        <h2>从菜单栏，看见每一天</h2>
        <div class="showcase">
          <LiveShowcase />
          <div class="items">
            <article v-for="[title, copy] in features" :key="title">
              <h3>{{ title }}</h3>
              <p>{{ copy }}</p>
            </article>
          </div>
        </div>
      </section>

      <section id="download" class="tint">
        <div class="wrap block">
          <h2>下载安装</h2>
          <div class="controls">
            <div class="tabs">
              <button
                v-for="(title, key) in { stable: '正式版 Stable', beta: '测试版 Beta' }"
                :key="key"
                :aria-pressed="channel === key"
                @click="channel = key"
              >
                {{ title }}
              </button>
            </div>
            <a :href="repo + '/releases/tag/v' + version">v{{ version }} ↗</a>
            <label
              >下载线路
              <select v-model="line">
                <option v-for="(name, i) in routes" :key="name" :value="i">{{ name }}</option>
              </select></label
            >
          </div>
          <p>
            {{
              channel === 'beta'
                ? '可抢先体验新功能，建议先备份记录。'
                : !available(version, 1)
                  ? '本次正式版仅适用于 Apple 芯片 Mac。其他电脑可选测试版。'
                  : '日常使用建议选择正式版。'
            }}
          </p>
          <div :key="channel + line" class="packages">
            <div v-for="(platform, i) in platforms" :key="platform.file">
              <strong>{{ platform.name }}</strong>
              <small
                >{{ i === 0 ? '机型已实机验收' : '预览构建'
                }}{{ i === index ? ' · 为你推荐' : '' }}</small
              >
              <a
                v-if="available(version, i)"
                :href="download(version, line, platform.file)"
                :aria-label="'下载 ' + platform.name"
                >下载 {{ i < 2 ? 'DMG' : 'EXE' }} ↓</a
              >
              <button v-else @click="channel = 'beta'">查看测试版 →</button>
            </div>
          </div>
          <div :key="line" class="checks">
            <a :href="download(version, line)">文件校验清单 SHA256SUMS.txt ↓</a
            ><span>{{
              line
                ? '正在使用第三方加速，建议与 GitHub 发布页的校验值核对。'
                : '下载慢？试试切换上方的下载线路。'
            }}</span>
          </div>
        </div>
      </section>

      <section id="guide" class="wrap block">
        <h2>三步开始使用</h2>
        <ol>
          <li>
            <h3>选择安装包</h3>
            <p>先看电脑型号，选对应的 Mac 或 Windows 版本。拿不准时，看看下方的常见问题。</p>
          </li>
          <li>
            <h3>安装时屿</h3>
            <p>Mac 双击 DMG，把 Timelet 拖进「应用程序」。Windows 双击 EXE，按提示安装。</p>
          </li>
          <li>
            <h3>记一件事</h3>
            <p>打开 Timelet，在菜单栏或系统托盘点时屿图标，再点「＋」，填好名称、日期并保存。</p>
          </li>
        </ol>
        <details open>
          <summary>Mac 提示「无法验证开发者」怎么办？</summary>
          <p>
            当前安装包未经 Apple
            签名和公证。如果无法确认来源，请停止安装。确认来自本项目发布页并信任这个版本后，关闭提示，按下图操作并确认。
          </p>
          <div class="flow">
            <span>系统设置 → 隐私与安全性</span>
            <span class="allow"><img :src="logo" width="36" alt="" /> Timelet <b>仍要打开</b></span>
          </div>
          <a href="https://support.apple.com/zh-cn/guide/mac-help/mh40616/mac"
            >查看 Apple 操作说明 ↗</a
          >
        </details>
      </section>
      <section id="faq" class="wrap block">
        <h2>常见问题</h2>
        <details v-for="[question, answer] in answers" :key="question">
          <summary>{{ question }}</summary>
          <p>{{ answer }}</p>
        </details>
      </section>
    </main>
    <footer class="wrap">
      <a href="#top">Timelet · 时屿 ↑</a><a :href="repo + '/releases'">历史版本 ↗</a>
    </footer>
  </div>
</template>
