<template>
  <div class="ocean" aria-hidden="true">
    <svg class="coast" viewBox="0 0 500 200">
      <defs>
        <linearGradient id="sun" x2="0" y2="1">
          <stop stop-color="#ffca83" />
          <stop offset="1" stop-color="#fff4cc" />
        </linearGradient>
      </defs>
      <circle cx="277" cy="122" r="56" fill="url(#sun)" />
      <g fill="none" stroke="currentColor" stroke-width="2">
        <path
          d="M308 55q9 -2 14 5q4 -10 15 -11 M353 73q6 -2 10 3q4 -7 10 -7 M279 39q6 -1 9 4q4 -8 10 -8"
        />
      </g>
      <path fill="#63b6bd" d="M0 137 Q62 99 114 133 T265 135 Q315 126 344 134 T500 147 V170H0Z" />
      <g fill="currentColor">
        <path d="M25 158L82 144L104 129L132 125L158 111L216 118L246 140L301 154Z" />
        <path fill="#3d9b8e" d="M55 151L126 120L165 109L217 116L245 140L193 124L132 131Z" />
        <path d="M144 114l10 -37 7 19 -4 -1 8 18 M212 119l8 -29 11 36 M124 127l9 -26 9 21" />
        <path fill="#f9fbec" d="M170 114L178 53H193L202 116Z" />
        <path d="M190 55L193 54L202 116L190 115Z" opacity=".3" />
        <path fill="#ec7852" d="M175 73H196L198 86H174Z M171 42L185 31L200 42Z" />
        <path d="M171 54H200V58H171Z M176 42H195V54H176Z M182 114V102a4 4 0 0 1 8 0V114Z" />
        <path fill="#ffda80" d="M179 44H192V52H179Z" />
        <circle class="lamp" cx="185" cy="48" r="6" fill="#ffefae" />
      </g>
    </svg>
    <svg class="surf" viewBox="0 0 1200 200" preserveAspectRatio="none">
      <defs>
        <linearGradient id="foam" x2="0" y2="1">
          <stop stop-color="var(--crest)" />
          <stop offset="1" stop-color="var(--deep)" />
        </linearGradient>
      </defs>
      <g
        v-for="n in 3"
        :key="n"
        :transform="'translate(0 ' + (n * 28 - 38) + ')'"
        :opacity="0.32 + n * 0.14"
      >
        <g
          class="current"
          :style="{ animationDuration: 28 - n * 6 + 's', animationDelay: -n * 5 + 's' }"
        >
          <path
            d="M-300 64 Q-150 108 0 64 T300 64 T600 64 T900 64 T1200 64 T1500 64 T1800 64 T2100 64 T2400 64 T2700 64 V230 H-300Z"
            fill="url(#foam)"
            stroke="#ffffffac"
            stroke-width="1.6"
          />
          <path
            v-for="i in 5"
            :key="i"
            d="M0 64 Q150 20 300 64 T600 64 T900 64 T1200 64 T1500 64 T1800 64 T2100 64 T2400 64"
            :transform="'translate(0 ' + 4 * i + ')'"
            stroke="#ffffff50"
            stroke-width=".85"
          />
        </g>
      </g>
    </svg>
  </div>
</template>
<style scoped>
.ocean {
  position: absolute;
  inset: 0;
  pointer-events: none;
  --crest: #66d9d3;
  --deep: #04769d;
  color: #15596b;
}
.dark .ocean {
  --crest: #209799;
  --deep: #082c4f;
  color: #0c4559;
}
.ocean svg {
  position: absolute;
  bottom: 0;
  stroke: none;
  height: auto;
  width: 100%;
}
.ocean .coast {
  width: clamp(330px, 32vw, 510px);
  left: 10%;
  bottom: 29px;
  mask-image: linear-gradient(90deg, transparent, #000 16% 67%, transparent);
}
.dark .coast {
  filter: saturate(0.7) brightness(0.76);
}
.ocean .surf {
  height: 157px;
}
@media (max-width: 850px) {
  .ocean .coast {
    width: 255px;
    bottom: 19px;
    left: -5%;
  }
  .ocean .surf {
    height: 90px;
    width: 170%;
  }
}
@media (prefers-reduced-motion: no-preference) {
  .current {
    animation: flow linear infinite;
  }
  .lamp {
    animation: beam 2.8s ease-in-out infinite alternate;
    transform-origin: 185px 48px;
  }
}
@keyframes flow {
  to {
    transform: translateX(-100%);
  }
}
@keyframes beam {
  to {
    transform: scale(4);
    opacity: 0.2;
  }
}
</style>
