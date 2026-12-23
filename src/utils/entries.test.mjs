import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import process from 'node:process';
import ts from 'typescript';

// 使用项目已有编译器，使回归用例也能在 Node 20 上运行。
const source = readFileSync(new URL('./entries.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
});
const u = await import(`data:text/javascript,${encodeURIComponent(outputText)}`);
const entry = (extra = {}) => ({
  id: 'a',
  name: '日期',
  entryType: 'countdown',
  date: '2026-09-07',
  pinned: false,
  createdAt: '2026-08-01T12:00:00+08:00',
  updatedAt: '2026-08-01T12:00:00+08:00',
  ...extra,
});
const translate = (key, params) => ({ key, ...params });
const compactMessages = {
  'config.repeat.daily': '每天',
  'config.repeat.workday': '周一至周五',
  'panel.compact.today': '今天',
  'panel.compact.soon': '即将',
  'panel.compact.expiredOnly': '已到时',
  'panel.compact.justStarted': '刚刚',
  'panel.compact.since': '已{duration}',
  'panel.compact.after': '{duration}后',
  'panel.compact.overdue': '超{duration}',
  'panel.compact.monthDay': '{month}月{day}日',
  'panel.compact.yearMonthDay': '{year}年{month}月{day}日',
  'panel.compact.duration.day': '{n}天',
  'panel.compact.duration.week': '{n}周',
  'panel.compact.duration.month': '{n}个月',
  'panel.compact.duration.year': '{n}年',
  'panel.compact.duration.daysHours': '{d}天{h}时',
  'panel.compact.duration.hours': '{h}时',
  'panel.compact.duration.hoursMinutes': '{h}时{m}分',
  'panel.compact.duration.minutes': '{m}分',
};
const compactTranslate = (key, params = {}) =>
  compactMessages[key].replace(/\{(\w+)\}/g, (_, name) => String(params[name]));

for (const timezone of ['Asia/Shanghai', 'America/New_York']) {
  test(`${timezone}：自然日、七天边界和跨日文案共用传入时钟`, () => {
    process.env.TZ = timezone;
    const now = new Date('2026-08-31T23:59:00').getTime();
    assert.equal(u.isExpiredCountdown(entry({ date: '2026-08-31' }), now), false);
    assert.equal(u.sectionOf(entry({ date: '2026-09-07' }), now), 'soon');
    assert.equal(u.sectionOf(entry({ date: '2026-09-08' }), now), 'later');
    assert.equal(u.sectionOf(entry({ entryType: 'elapsed' }), now), 'elapsed');
    assert.deepEqual(u.formatEntryText(entry({ date: '2026-09-01' }), now, translate), {
      key: 'panel.daysLeft',
      days: 1,
    });
    assert.deepEqual(u.formatEntryText(entry({ date: '2026-09-01' }), now + 120000, translate), {
      key: 'panel.today',
    });
    assert.deepEqual(u.formatEntryText(entry({ entryType: 'elapsed' }), now, translate), {
      key: 'panel.notStarted',
      days: 7,
    });
  });
}

test('夏令时回拨不提前过期或卡住循环，春季跳时按本地时区顺延', () => {
  process.env.TZ = 'America/New_York';
  const autumn = new Date('2026-11-01T23:30:00').getTime();
  assert.equal(u.isExpiredCountdown(entry({ date: '2026-11-01' }), autumn), false);
  const loop = entry({ date: '2026-01-01', time: '00:30', repeat: 'daily' });
  assert.equal(u.effectiveDateIso(loop, new Date('2026-11-01T01:00:00').getTime()), '2026-11-02');
  const spring = new Date('2026-03-08T00:00:00').getTime();
  assert.equal(u.daysBetween(new Date(spring), '2026-03-09'), 1);
  assert.equal(
    u.effectiveTime(entry({ date: '2026-03-01', time: '02:30', repeat: 'daily' }), spring),
    '03:30',
  );
  assert.equal(
    u
      .effectiveDeadline(entry({ date: '2026-03-01', time: '02:30', repeat: 'daily' }), spring)
      .getHours(),
    3,
  );
});

test('未来循环保留锚点，周末顺延，确切日期与相对值一致', () => {
  process.env.TZ = 'Asia/Shanghai';
  const now = new Date('2026-08-31T12:00:00').getTime();
  const loop = entry({ date: '2036-09-06', time: '09:00', repeat: 'workday' });
  const next = u.effectiveDeadline(loop, now);
  assert.ok(next >= u.entryDeadline(loop));
  assert.ok(next.getDay() >= 1 && next.getDay() <= 5);
  const exact = entry({ date: '2026-08-31', time: '12:00', repeat: 'daily' });
  assert.equal(u.effectiveDeadline(exact, now).getTime(), now);
  assert.equal(u.effectiveDateIso(exact, now + 1), '2026-09-01');
});

test('周、月、年循环按原始锚点选择实际日期', () => {
  process.env.TZ = 'Asia/Shanghai';
  for (const [repeat, date, now, expected] of [
    ['weekly', '2026-05-11', '2026-05-10T10:00:00', '2026-05-11'],
    ['weekly', '2026-05-11', '2026-05-11T09:00:01', '2026-05-18'],
    ['monthly', '2024-01-31', '2024-02-01T10:00:00', '2024-02-29'],
    ['monthly', '2024-01-31', '2024-03-01T10:00:00', '2024-03-31'],
    ['yearly', '2024-02-29', '2025-02-01T10:00:00', '2025-02-28'],
    ['yearly', '2024-02-29', '2028-02-01T10:00:00', '2028-02-29'],
  ]) {
    const loop = entry({ date, repeat, time: '09:00' });
    assert.equal(u.effectiveDateIso(loop, Date.parse(now)), expected);
  }
});

test('循环进度按上次实际发生计算，保留夏令时两侧的原始时刻', () => {
  process.env.TZ = 'America/New_York';
  const loop = entry({
    date: '2026-03-01',
    repeat: 'weekly',
    time: '02:30',
    createdAt: '2026-02-01T00:00:00Z',
  });
  const now = Date.parse('2026-03-08T03:30:00');
  assert.equal(u.effectiveTime(loop, now), '03:30');
  assert.equal(u.effectiveTime(loop, now + 1), '02:30');
  const progress = u.entryProgress(loop, now + 1);
  assert.equal(progress.start, '2026-03-08');
  assert.equal(progress.end, '2026-03-15');
});

test('每日 17:00 在到达后推进到次日，单次条目保持过期', () => {
  process.env.TZ = 'Asia/Shanghai';
  const daily = entry({ date: '2026-09-01', time: '17:00', repeat: 'daily' });
  const before = new Date('2026-09-01T09:30:00').getTime();
  assert.equal(u.effectiveDateIso(daily, before), '2026-09-01');
  assert.deepEqual(u.formatEntryText(daily, before, translate), {
    key: 'panel.left.hoursMinutes',
    h: 7,
    m: 30,
  });

  const exact = new Date('2026-09-01T17:00:00').getTime();
  assert.equal(u.effectiveDeadline(daily, exact).getTime(), exact);
  assert.equal(u.formatEntryText(daily, exact, translate).key, 'panel.soon');

  const after = exact + 1000;
  assert.equal(u.effectiveDateIso(daily, after), '2026-09-02');
  assert.deepEqual(u.formatEntryText(daily, after, translate), {
    key: 'panel.left.hoursMinutes',
    h: 23,
    m: 59,
  });

  const once = entry({ date: '2026-09-01', time: '17:00' });
  assert.equal(u.effectiveDateIso(once, after), '2026-09-01');
  assert.equal(u.isExpiredCountdown(once, after), true);
  assert.equal(u.formatEntryText(once, after, translate).key, 'panel.expiredOnly');
});

test('快捷面板使用短时间值与精简日期，方向信息不丢失', () => {
  process.env.TZ = 'Asia/Shanghai';
  const now = new Date('2026-09-01T09:30:00').getTime();
  const daily = entry({ date: '2026-09-01', time: '17:00', repeat: 'daily' });
  assert.equal(u.formatCompactEntryText(daily, now, compactTranslate), '7时30分');
  assert.equal(u.formatCompactEntryMeta(daily, now, compactTranslate), '每天 · 17:00');
  assert.equal(
    u.formatCompactEntryText(daily, new Date('2026-09-01T16:00:00').getTime(), compactTranslate),
    '1时',
  );
  assert.equal(
    u.formatCompactEntryText(daily, new Date('2026-09-01T16:59:00').getTime(), compactTranslate),
    '1分',
  );

  const once = entry({ date: '2026-09-12', time: '08:30' });
  assert.equal(u.formatCompactEntryMeta(once, now, compactTranslate), '9月12日 · 08:30');
  assert.equal(
    u.formatCompactEntryText(once, new Date('2026-09-12T08:30:01').getTime(), compactTranslate),
    '已到时',
  );

  const futureElapsed = entry({ entryType: 'elapsed', date: '2026-09-08' });
  assert.equal(u.formatCompactEntryText(futureElapsed, now, compactTranslate), '7天后');
});

test('周一至周五在周五到达后推进到下周一', () => {
  process.env.TZ = 'Asia/Shanghai';
  const workday = entry({ date: '2026-09-01', time: '17:00', repeat: 'workday' });
  const fridayAfter = new Date('2026-09-04T17:00:01').getTime();
  const next = u.effectiveDeadline(workday, fridayAfter);
  assert.equal(u.effectiveDateIso(workday, fridayAfter), '2026-09-07');
  assert.equal(next.getDay(), 1);
  assert.equal(u.sectionOf(workday, fridayAfter), 'soon');
  const progress = u.entryProgress(workday, fridayAfter);
  assert.equal(progress.start, '2026-09-04');
  assert.equal(progress.end, '2026-09-07');
  assert.ok(progress.progress > 0 && progress.progress < 1);
});

test('面板按条目限额，排除归档与近屿重复，无进度区间不隐藏条目', () => {
  const now = new Date('2026-08-31T12:00:00').getTime();
  const items = Array.from({ length: 50 }, (_, i) =>
    entry({ id: `${i}`, pinned: i === 0, archived: i === 1 }),
  );
  const selected = u.panelSelection(items, '0', now, true);
  const ids = [
    selected.featured?.id,
    ...selected.groups.flatMap((g) => g.items.map((e) => e.id)),
  ].filter(Boolean);
  assert.equal(ids.length, 6);
  assert.equal(new Set(ids).size, 6);
  assert.ok(!ids.includes('1'));
  const invalid = entry({ pinned: true, createdAt: 'broken' });
  assert.equal(u.featuredEntry([invalid], invalid.id), invalid);
  assert.equal(u.entryProgress(invalid, now), null);
  assert.equal(u.panelSelection([invalid], null, now, true).groups[0].items.length, 1);
  assert.equal(u.panelSelection([entry({ pinned: true })], 'a', now, true).groups.length, 0);
});

test('近屿由显式单选决定，可展示正数日和被普通筛选隐藏的过期条目', () => {
  const now = new Date('2026-09-10T12:00:00').getTime();
  const elapsed = entry({ id: 'elapsed', entryType: 'elapsed', date: '2026-08-01' });
  assert.equal(u.featuredEntry([elapsed], 'elapsed'), elapsed);
  assert.equal(u.entryProgress(elapsed, now), null);

  const expired = entry({ id: 'expired', date: '2026-09-01' });
  const selected = u.panelSelection([expired], 'expired', now, false);
  assert.equal(selected.featured, expired);
  assert.equal(selected.groups.length, 0);
});

test('整月差对称，时刻正数日不误称过期，无效日期不产生数字', () => {
  const now = new Date('2026-09-01T12:00:00').getTime();
  assert.equal(u.entryUnitValue(entry({ date: '2026-08-31' }), 'month', now), 0);
  assert.equal(
    u.formatEntryText(
      entry({ entryType: 'elapsed', date: '2026-09-01', time: '11:00' }),
      now,
      translate,
    ).key,
    'panel.elapsedTime.hoursMinutes',
  );
  assert.equal(u.isValidDate('2026-02-30'), false);
  assert.equal(u.entryProgress(entry({ createdAt: 'broken' }), now), null);
});

test('结构刷新边界取最早到期或次日零点', () => {
  process.env.TZ = 'Asia/Shanghai';
  const now = Date.parse('2026-09-07T08:00');
  assert.equal(u.nextStructureBoundary([], now), Date.parse('2026-09-08T00:00'));
  const timed = entry({ id: 'timed', date: '2026-09-07', time: '10:00' });
  assert.equal(u.nextStructureBoundary([timed], now), Date.parse('2026-09-07T10:00') + 1);
  const daily = entry({ id: 'daily', date: '2026-09-01', time: '09:00', repeat: 'daily' });
  assert.equal(u.nextStructureBoundary([daily], now), Date.parse('2026-09-07T09:00') + 1);
  const dated = entry({ id: 'dated', date: '2026-09-07' });
  assert.equal(u.nextStructureBoundary([dated], now), Date.parse('2026-09-08T00:00'));
});

test('面板先按分区展开，置顶不跨区提前', () => {
  const now = new Date('2026-09-10T12:00:00').getTime();
  const elapsed = entry({ id: 'elapsed', entryType: 'elapsed', date: '2026-09-01' });
  const laterPinned = entry({ id: 'pinned', pinned: true, date: '2026-09-20' });
  const nowItem = entry({ id: 'now', date: '2026-09-10' });
  const selected = u.panelSelection([laterPinned, elapsed, nowItem], null, now, true, 6);
  assert.deepEqual(
    selected.groups.map((group) => [group.key, group.items.map((item) => item.id)]),
    [
      ['now', ['now']],
      ['elapsed', ['elapsed']],
      ['later', ['pinned']],
    ],
  );
});

const reminder = (extra = {}) => entry({ entryType: 'reminder', time: '09:00', ...extra });

test('提醒筛选可匹配标题和备注，并排除其它类型', () => {
  const byName = reminder({ id: 'name', name: 'Standup' });
  const byNote = reminder({ id: 'note', note: 'STANDUP agenda' });
  const countdown = entry({ name: 'Standup' });
  assert.deepEqual(u.filterEntries([byName, byNote, countdown], 'reminder', ' standUP '), [
    byName,
    byNote,
  ]);
});

test('按组名搜索可与类型及分组筛选叠加', () => {
  const work = reminder({ id: 'work', groupId: 'a' });
  const personal = reminder({ id: 'personal', groupId: 'b', note: 'Team notes' });
  const countdown = entry({ id: 'countdown', groupId: 'a' });
  const ungrouped = reminder({ id: 'ungrouped' });
  const entries = [work, personal, countdown, ungrouped];
  const groupNames = new Map([
    ['a', 'Team'],
    ['b', 'Personal'],
  ]);
  assert.deepEqual(u.filterEntries(entries, 'reminder', ' TEAM ', { groupNames }), [
    work,
    personal,
  ]);
  assert.deepEqual(u.filterEntries(entries, 'reminder', 'team', { groupId: 'a', groupNames }), [
    work,
  ]);
  assert.deepEqual(u.filterEntries(entries, undefined, '', { groupId: 'a' }), [work, countdown]);
  groupNames.set('a', 'Design');
  assert.deepEqual(u.filterEntries(entries, undefined, 'design', { groupNames }), [
    work,
    countdown,
  ]);
  assert.deepEqual(u.filterEntries(entries, undefined, 'team', { groupNames: new Map() }), [
    personal,
  ]);
});

test('待处理提醒先于置顶条目且加入此时分区，手动顺序保持有效', () => {
  const now = new Date('2026-09-08T10:00:00').getTime();
  const pending = reminder({ id: 'pending', sortIndex: 2 });
  const pinned = entry({ id: 'pinned', pinned: true, date: '2026-09-08' });
  const timingFor = (item) => (item.id === pending.id ? { pending: true } : undefined);
  assert.deepEqual(u.groupForConfig([pinned, pending], now, timingFor), [
    { key: 'now', items: [pending, pinned] },
  ]);
  assert.deepEqual(
    u
      .sortEntries([pinned, { ...pending, sortIndex: undefined }], now, timingFor)
      .map((item) => item.id),
    ['pending', 'pinned'],
  );
  assert.deepEqual(u.sortEntries([pinned, pending], now, timingFor), [pinned, pending]);
  const first = entry({ id: 'first', sortIndex: 1 });
  assert.deepEqual(u.sortEntries([pending, first], now, timingFor), [first, pending]);
});

test('提醒显示和分区采用后端发生时间', () => {
  const item = reminder({ repeat: 'workday' });
  const now = new Date('2026-09-07T08:00:00').getTime();
  const timing = { plannedAt: new Date('2026-09-16T13:37:00').toISOString() };
  assert.equal(u.formatCompactEntryText(item, now, compactTranslate, timing), '13:37');
  assert.equal(u.formatCompactEntryMeta(item, now, compactTranslate, timing), '9月16日');
  assert.equal(u.sectionOf(item, now, timing), 'later');
});

test('循环提醒越过旧快照后及时推进，待处理的发生仍显示原时刻', () => {
  process.env.TZ = 'Asia/Shanghai';
  const item = reminder({ date: '2026-09-07', repeat: 'weekly' });
  const planned = new Date('2026-09-07T09:00:00');
  const now = planned.getTime() + 1_000;
  const timing = { plannedAt: planned.toISOString() };
  assert.equal(u.effectiveDateIso(item, now, timing), '2026-09-14');
  assert.equal(
    u.effectiveDeadline(item, now, { ...timing, pending: true }).getTime(),
    planned.getTime(),
  );
});

test('提醒可设为近屿，单次完成后暂时移出近屿和面板', () => {
  const item = reminder();
  const now = new Date('2026-09-07T08:00:00').getTime();
  assert.equal(u.featuredEntry([item], item.id), item);
  assert.equal(u.entryProgress(item, now), null);
  assert.equal(
    u.featuredEntry([item], item.id, () => ({ completed: true })),
    null,
  );
  assert.deepEqual(
    u.panelSelection([item], item.id, now, true, 6, () => ({ completed: true })),
    {
      featured: null,
      groups: [],
    },
  );
});

test('提醒占用面板限额，逾期待处理保留，近屿和归档不重复计入', () => {
  const now = new Date('2026-09-08T08:00:00').getTime();
  const featured = reminder({ id: 'featured' });
  const pending = reminder({ id: 'pending' });
  const expired = reminder({ id: 'expired' });
  const archived = reminder({ id: 'archived', archived: true });
  const upcoming = Array.from({ length: 5 }, (_, index) =>
    reminder({ id: String(index), date: '2026-09-09' }),
  );
  const selected = u.panelSelection(
    [featured, pending, expired, archived, ...upcoming],
    featured.id,
    now,
    false,
    5,
    (item) => (item.id === pending.id ? { pending: true } : undefined),
  );
  assert.equal(selected.featured, featured);
  assert.deepEqual(
    selected.groups.flatMap((group) => group.items.map((item) => item.id)),
    ['pending', '0', '1', '2'],
  );
});

const scheduled = (local) => ({
  localDate: local.slice(0, 10),
  plannedAt: new Date(local).toISOString(),
});

test('时线沿用分组、类型与关键词筛选，当日排序忽略置顶和手动顺序', () => {
  const now = Date.parse('2026-09-07T08:00');
  const items = [
    entry({ id: 'late', groupId: 'g', time: '16:30', pinned: true, sortIndex: 0 }),
    entry({ id: 'tie-b', groupId: 'g', time: '10:00', sortIndex: 1 }),
    entry({ id: 'tie-a', groupId: 'g', time: '10:00', sortIndex: 2 }),
    entry({ id: 'outside-group', time: '09:00' }),
    entry({ id: 'wrong-type', groupId: 'g', entryType: 'reminder', time: '09:00' }),
  ];
  const filtered = u.filterEntries(items, 'countdown', '海边', {
    groupId: 'g',
    groupNames: new Map([['g', '海边旅行']]),
  });
  const { days } = u.timelineGroups(filtered, now);
  assert.deepEqual(
    days.map(({ date, today, items }) => [date, today, items.map((e) => e.id)]),
    [['2026-09-07', true, ['tie-a', 'tie-b', 'late']]],
  );
  assert.deepEqual(
    items.map((item) => item.id),
    ['late', 'tie-b', 'tie-a', 'outside-group', 'wrong-type'],
  );
});

test('时线按实际发生日分组，已开始的正数日进入历时，未来正数日保留在日期线上', () => {
  const now = Date.parse('2026-09-07T10:00');
  const snoozed = reminder({ id: 'snoozed', date: '2026-09-06', time: '22:00' });
  const timing = { pending: true, plannedAt: scheduled('2026-09-07T13:00').plannedAt };
  const elapsed = entry({ id: 'elapsed', entryType: 'elapsed', date: '2026-09-01' });
  const future = entry({ id: 'future', entryType: 'elapsed', date: '2026-09-07', time: '14:00' });
  const past = entry({ id: 'past', date: '2026-09-05' });
  const loop = entry({ id: 'loop', date: '2026-09-06', repeat: 'weekly', time: '09:00' });
  const { days, elapsed: ongoing } = u.timelineGroups(
    [loop, future, elapsed, past, snoozed],
    now,
    (item) => (item.id === snoozed.id ? timing : undefined),
  );
  assert.equal(days[1].date, u.effectiveDateIso(snoozed, now, timing));
  assert.deepEqual(
    days.map((day) => day.items.map((item) => item.id)),
    [['past'], ['snoozed', 'future'], ['loop']],
  );
  assert.deepEqual(ongoing, [elapsed]);
});

test('单次倒数按自然日共享进度，并显示后端下一阶段提醒', () => {
  const item = entry({
    date: '2026-09-09',
    createdAt: scheduled('2026-09-01T17:00').plannedAt,
    notification: { countdownStages: true },
  });
  const now = Date.parse('2026-09-05T08:00');
  const next = scheduled('2026-09-08T09:00');
  const range = u.timelineProgress(item, now, undefined, next);
  assert.equal(range.progress, 0.5);
  assert.equal(range.progress, u.entryProgress(item, now).progress);
  assert.equal(u.dateIso(range.start), '2026-09-01');
  assert.equal(u.dateIso(range.end), '2026-09-09');
  assert.equal(range.stage.toISOString(), next.plannedAt);
  assert.equal(
    u.timelineProgress(item, now, undefined, scheduled('2026-09-09T09:00')).stage,
    undefined,
  );
});

test('循环区间以已有发生时间为终点，首次循环以创建时间为下限', () => {
  const item = entry({
    date: '2026-09-01',
    time: '16:00',
    repeat: 'daily',
    createdAt: scheduled('2026-09-06T20:00').plannedAt,
  });
  const now = Date.parse('2026-09-07T12:00');
  const timing = { plannedAt: scheduled('2026-09-08T16:00').plannedAt };
  const range = u.timelineProgress(item, now, timing);
  assert.equal(range.start.getTime(), Date.parse('2026-09-07T16:00'));
  assert.equal(range.end.getTime(), u.effectiveDeadline(item, now, timing).getTime());
  assert.equal(range.progress, 0);
  const first = u.timelineProgress(item, now);
  assert.equal(first.start.getTime(), Date.parse('2026-09-06T20:00'));
  assert.equal(first.progress, 0.8);
});

test('正数里程碑终点沿用后端的闰日周年和整百天计划', () => {
  const now = Date.parse('2025-02-27T18:00');
  const anchor = entry({ entryType: 'elapsed', date: '2024-02-29' });
  const anniversary = { ...anchor, notification: { anniversary: true } };
  const hundredDays = { ...anchor, notification: { hundredDays: true } };
  const year = u.timelineProgress(anniversary, now, undefined, scheduled('2025-02-28T09:00'));
  const hundred = u.timelineProgress(hundredDays, now, undefined, scheduled('2025-04-04T09:00'));
  assert.equal(year.progress, 364 / 365);
  assert.equal(u.dateIso(year.end), '2025-02-28');
  assert.equal(hundred.progress, 364 / 400);
  assert.equal(u.dateIso(hundred.start), anchor.date);
  const timed = { ...anniversary, time: '09:00' };
  const endpoint = scheduled('2025-02-28T09:00');
  const timedRange = u.timelineProgress(timed, now, undefined, endpoint);
  assert.equal(timedRange.end.toISOString(), endpoint.plannedAt);
  assert.equal(
    timedRange.progress,
    (now - timedRange.start.getTime()) /
      (Date.parse(endpoint.plannedAt) - timedRange.start.getTime()),
  );
});

test('时线无有效区间时省略进度，过期的调度结果不能充当下一里程碑', () => {
  const now = Date.parse('2026-09-07T12:00');
  const next = scheduled('2026-09-08T09:00');
  const elapsed = entry({
    entryType: 'elapsed',
    date: '2026-06-01',
    notification: { hundredDays: true },
  });
  assert.equal(u.timelineProgress(reminder({ repeat: 'daily' }), now, undefined, next), null);
  assert.equal(u.timelineProgress(entry({ archived: true }), now), null);
  assert.equal(u.timelineProgress(entry({ date: '2026-09-06' }), now), null);
  assert.equal(
    u.timelineProgress(entry({ createdAt: scheduled('2026-09-07T01:00').plannedAt }), now),
    null,
  );
  assert.equal(u.timelineProgress(elapsed, now), null);
  assert.equal(u.timelineProgress(elapsed, now, undefined, scheduled('2026-09-07T09:00')), null);
  assert.equal(u.timelineProgress({ ...elapsed, date: '2026-09-08' }, now, undefined, next), null);
});

test('纯日期倒数日支持周/月/年重复，当天保持命中、次日零点滚存到下一周期', () => {
  const birthday = entry({
    date: '2025-05-20',
    repeat: 'yearly',
    displayUnit: 'month',
    createdAt: '2025-01-01T00:00:00Z',
  });
  const onBirthday = new Date('2026-05-20T23:30');
  assert.equal(u.effectiveDateIso(birthday, onBirthday.getTime()), '2026-05-20');
  assert.equal(u.entryDays(birthday, u.startOfToday(onBirthday.getTime())), 0);
  assert.equal(u.isExpiredCountdown(birthday, onBirthday.getTime()), false);
  assert.deepEqual(u.entryDisplayValue(birthday, onBirthday.getTime()), {
    value: 0,
    unit: 'month',
  });

  const nextDay = new Date('2026-05-21T00:05');
  assert.equal(u.effectiveDateIso(birthday, nextDay.getTime()), '2027-05-20');
  assert.equal(u.entryDays(birthday, u.startOfToday(nextDay.getTime())), 364);
  assert.equal(u.isExpiredCountdown(birthday, nextDay.getTime()), false);
  assert.deepEqual(u.entryDisplayValue(birthday, nextDay.getTime()), {
    value: 11,
    unit: 'month',
  });
  const progress = u.entryProgress(birthday, nextDay.getTime());
  assert.equal(progress.end, '2027-05-20');
  assert.equal(progress.days, 364);
});

test('纯日期目标与通知分开，完成、九点和午夜前后各视图日期一致', () => {
  process.env.TZ = 'Asia/Shanghai';
  const birthday = entry({ date: '2024-02-29', repeat: 'yearly' });
  for (const [local, pending, expected] of [
    ['2026-02-28T08:59', false, '2026-02-28'],
    ['2026-02-28T09:01', true, '2026-02-28'],
    ['2026-02-28T09:01', false, '2026-02-28'],
    ['2026-02-28T23:59', false, '2026-02-28'],
    ['2026-03-01T00:00', false, '2027-02-28'],
  ]) {
    const now = Date.parse(local);
    const today = expected === '2026-02-28';
    const timing = {
      pending,
      plannedAt: scheduled(local.endsWith('08:59') ? '2026-02-28T09:00' : '2027-02-28T09:00')
        .plannedAt,
    };
    assert.equal(
      u.formatEntryText(birthday, now, translate, timing).key,
      today ? 'panel.today' : 'panel.daysLeft',
    );
    assert.equal(u.effectiveDateIso(birthday, now, timing), expected);
    assert.ok(u.formatEntryScheduleMeta(birthday, now, (k) => k, timing).includes(expected));
    assert.equal(u.sectionOf(birthday, now, timing), today ? 'now' : 'later');
    assert.equal(u.timelineGroups([birthday], now, () => timing).days[0].date, expected);
  }
});

test('仅记录标记只取决于提醒条目的通知规则，保留投递异常和待处理状态', () => {
  const reminder = entry({ entryType: 'reminder' });
  assert.equal(u.reminderStatusKey(reminder), 'reminder.recordOnlyTag');
  assert.equal(u.reminderStatusKey({ ...reminder, notification: null }), 'reminder.recordOnlyTag');
  assert.equal(u.reminderStatusKey(entry()), '');
  const enabled = { ...reminder, notification: {} };
  assert.equal(u.reminderStatusKey(enabled), '');
  assert.equal(u.reminderStatusKey(enabled, { delivery: 'submitted' }), 'reminder.pending');
  for (const delivery of ['failed', 'needsConfirmation']) {
    assert.equal(u.reminderStatusKey(enabled, { delivery }), 'reminder.delivery.' + delivery);
  }
});
