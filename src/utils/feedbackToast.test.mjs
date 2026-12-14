import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { compileScript, parse } from 'vue/compiler-sfc';
import { createRenderer, h, nextTick, reactive } from 'vue';
import { createI18n } from 'vue-i18n';
import ts from 'typescript';

// 编译实际组件，用 Vue 自定义渲染器在 Node 中测试生命周期，不依赖浏览器。
const source = readFileSync(new URL('../components/FeedbackToast.vue', import.meta.url), 'utf8');
const { content } = compileScript(parse(source).descriptor, { id: 'toast', inlineTemplate: true });
const { outputText } = ts.transpileModule(content, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
});
const component = {};
new Function('exports', 'require', outputText)(component, createRequire(import.meta.url));
const noop = () => {};
const element = () => ({});
const renderer = createRenderer({
  createElement: element,
  createText: element,
  createComment: element,
  setText: noop,
  setElementText: noop,
  patchProp: noop,
  insert: noop,
  remove: noop,
  parentNode: element,
  nextSibling: noop,
});

function mount(t, props = {}) {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  return mountToast(t, props);
}

function mountToast(t, props = {}) {
  const state = reactive({ key: 0, message: '已保存', ...props });
  const dismiss = t.mock.fn();
  const app = renderer.createApp({
    render() {
      const { action, ...attrs } = state;
      return h(
        component.default,
        { ...attrs, onDismiss: dismiss },
        action ? { default: () => h('button') } : {},
      );
    },
  });
  app.use(
    createI18n({ legacy: false, locale: 'zh', messages: { zh: { common: { dismiss: '关闭' } } } }),
  );
  app.mount({});
  return { state, count: () => dismiss.mock.callCount(), unmount: () => app.unmount() };
}

test('普通提示在 1800ms 后只关闭一次，同文案重发和更换文案均重新计时', async (t) => {
  const { state, count, unmount } = mount(t);
  t.mock.timers.tick(1000);
  state.key++;
  await nextTick();
  t.mock.timers.tick(1000);
  assert.equal(count(), 0);
  state.message = '已置顶';
  await nextTick();
  t.mock.timers.tick(1799);
  assert.equal(count(), 0);
  t.mock.timers.tick(1);
  assert.equal(count(), 1);
  t.mock.timers.tick(2000);
  assert.equal(count(), 1);
  unmount();
});

test('错误、交互及后续加入撤销按钮的提示保持显示，卸载取消定时器', async (t) => {
  const { state, count, unmount } = mount(t);
  for (const prop of ['error', 'interactive', 'action']) {
    state[prop] = true;
    await nextTick();
    t.mock.timers.tick(5000);
    assert.equal(count(), 0);
    state[prop] = false;
    await nextTick();
  }
  unmount();
  t.mock.timers.tick(5000);
  assert.equal(count(), 0);
});

test('查看更新按钮使版本提示常驻，已保存独立计时关闭', (t) => {
  const notice = mount(t, { message: '发现新版本 v1.2.3', action: true });
  const saved = mountToast(t);
  t.mock.timers.tick(1800);
  assert.equal(saved.count(), 1);
  assert.equal(notice.count(), 0);
  saved.unmount();
  t.mock.timers.tick(60000);
  assert.equal(notice.count(), 0);
  notice.unmount();
});
