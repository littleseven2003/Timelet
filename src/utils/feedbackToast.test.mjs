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
const element = () => ({ children: new Set() });
const renderer = createRenderer({
  createElement: element,
  createText: element,
  createComment: element,
  setText: noop,
  setElementText: noop,
  patchProp(node, key, _, value) {
    node[key] = value;
  },
  insert(node, parent) {
    node.parent = parent;
    parent.children.add(node);
  },
  remove(node) {
    node.parent.children.delete(node);
  },
  parentNode: (node) => node.parent,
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
  const root = element();
  app.mount(root);
  const hasClose = () =>
    [...root.children].some((toast) =>
      [...toast.children].some((node) => node.class === 'toast__close'),
    );
  return { state, hasClose, count: () => dismiss.mock.callCount(), unmount: () => app.unmount() };
}

test('普通提示无关闭按钮，1200ms 后只关闭一次，同文案重发和更换文案均重新计时', async (t) => {
  const { state, hasClose, count, unmount } = mount(t);
  assert.equal(hasClose(), false);
  t.mock.timers.tick(1000);
  state.key++;
  await nextTick();
  t.mock.timers.tick(1000);
  assert.equal(count(), 0);
  state.message = '已置顶';
  await nextTick();
  t.mock.timers.tick(1199);
  assert.equal(count(), 0);
  t.mock.timers.tick(1);
  assert.equal(count(), 1);
  t.mock.timers.tick(2000);
  assert.equal(count(), 1);
  unmount();
});

test('错误、交互、常驻及后续加入撤销按钮的提示保留关闭按钮，卸载取消定时器', async (t) => {
  const { state, hasClose, count, unmount } = mount(t);
  for (const prop of ['error', 'interactive', 'persistent', 'action']) {
    state[prop] = true;
    await nextTick();
    assert.equal(hasClose(), true);
    t.mock.timers.tick(5000);
    assert.equal(count(), 0);
    state[prop] = false;
    await nextTick();
    assert.equal(hasClose(), false);
  }
  unmount();
  t.mock.timers.tick(5000);
  assert.equal(count(), 0);
});

test('查看更新按钮使版本提示常驻，已保存独立计时关闭', (t) => {
  const notice = mount(t, { message: '发现新版本 v1.2.3', action: true });
  const saved = mountToast(t);
  t.mock.timers.tick(1200);
  assert.equal(saved.count(), 1);
  assert.equal(notice.count(), 0);
  saved.unmount();
  t.mock.timers.tick(60000);
  assert.equal(notice.count(), 0);
  notice.unmount();
});
