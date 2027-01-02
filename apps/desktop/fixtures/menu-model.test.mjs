// 메뉴 병합 규칙: 한 번만 보이고, 아무것도 잃지 않고, 탭 종류를 따르고, 늦은 답은 버린다.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const { buildMenus, forMac, menuRefresher, parseStudioId } = await import('../src/menu-model.ts');

const t = (s) => s;
const cmd = (commandId, more = {}) => ({ commandId, label: commandId, enabled: true, ...more });
const hf = (templateId, bold) =>
  cmd('page:apply-hf-template', { label: '왼쪽 쪽 번호', params: { isHeader: 'true', applyTo: '0', templateId }, ...(bold ? { bold } : {}) });
const SEP = { label: '', enabled: false, separator: true };
const sub = (label, submenu, enabled = true) => ({ label, enabled, submenu });
const menu = (menuId, items) => ({ menuId, label: menuId, items });

// 임베드 studio가 주는 모양(일부).
const STUDIO = [
  menu('file', [cmd('file:page-setup'), SEP, cmd('file:about')]),
  menu('edit', [cmd('edit:undo', { enabled: false }), cmd('edit:redo'), SEP, cmd('edit:cut'), cmd('edit:copy'),
    cmd('edit:paste'), cmd('edit:format-copy'), SEP, cmd('edit:select-all'), cmd('edit:find'), cmd('edit:goto')]),
  menu('view', [cmd('view:zoom-in'), sub('배율', [cmd('view:zoom-fit-page'), cmd('view:zoom-100'), cmd('view:zoom-200')]),
    cmd('view:ctrl-mark', { checked: true })]),
  menu('insert', [cmd('insert:image'), cmd('insert:footnote'), cmd('insert:endnote'),
    sub('캡션', [cmd('insert:caption-top', { enabled: false })])]),
  menu('format', [cmd('format:bold', { checked: true }), cmd('format:char-shape')]),
  menu('page', [cmd('page:setup'),
    sub('머리말', [sub('양쪽', [hf('1'), hf('6', true)]), cmd('page:header-create')], false),
    cmd('page:break')]),
  menu('table', [cmd('table:create'), cmd('table:cell-merge', { enabled: false })]),
  menu('tool', [cmd('tool:options')]),
];

const flat = (items) => items.flatMap((i) => (i ? [i, ...flat(i.children ?? [])] : []));
const all = (menus) => menus.flatMap((m) => flat(m.items));
const byId = (menus, id) => all(menus).filter((i) => i.id === id);
const ids = (menus, menuId) => flat(menus.find((m) => m.id === menuId).items).map((i) => i.id);

const commandsOf = (items) =>
  items.flatMap((i) => [...(i.commandId ? [i.commandId] : []), ...commandsOf(i.submenu ?? [])]);

test('every tab kind has the same common titles, HWP adds page, table and tools', () => {
  const titles = (kind) => buildMenus(kind, null, t).map((m) => m.id);
  assert.deepEqual(titles('home'), ['file', 'edit', 'view', 'insert', 'format', 'help']);
  assert.deepEqual(titles('office'), titles('home'));
  assert.deepEqual(titles('hwp'), ['file', 'edit', 'view', 'insert', 'format', 'page', 'table', 'tool', 'help']);
});

test('nothing is lost: each studio command is shown or has an app twin', () => {
  const shown = all(buildMenus('hwp', STUDIO, t));
  const studio = new Set(shown.filter((i) => i.id.startsWith('studio:')).map((i) => i.id.slice(7)));
  const appIds = new Set(shown.map((i) => i.id));
  const TWIN = {
    'file:about': 'about', 'edit:undo': 'undo', 'edit:redo': 'redo', 'edit:cut': 'cut', 'edit:copy': 'copy',
    'edit:paste': 'paste', 'edit:select-all': 'select-all', 'edit:find': 'find', 'view:zoom-in': 'zoom-in',
    'view:zoom-fit-page': 'zoom-fit', 'view:zoom-100': 'zoom-actual', 'insert:image': 'insert-image',
    'insert:footnote': 'insert-footnote', 'format:bold': 'bold', 'page:header-create': 'insert-header',
    'table:create': 'insert-table', 'page:setup': 'studio:file:page-setup',
  };
  for (const command of STUDIO.flatMap((m) => commandsOf(m.items))) {
    if (command === 'page:apply-hf-template') continue;
    assert.ok(studio.has(command) || appIds.has(TWIN[command]), command);
    // 겹치는 것은 한 번만.
    assert.ok(!(studio.has(command) && appIds.has(TWIN[command])), `${command} twice`);
  }
});

test('nothing appears twice', () => {
  for (const kind of ['home', 'hwp', 'office']) {
    const list = all(buildMenus(kind, STUDIO, t)).filter((i) => !i.children).map((i) => i.id);
    assert.deepEqual(list.filter((id, n) => list.indexOf(id) !== n), [], kind);
  }
});

test('app items take the state of the studio command they stand for', () => {
  const menus = buildMenus('hwp', STUDIO, t);
  assert.equal(byId(menus, 'undo')[0].enabled, false);
  assert.equal(byId(menus, 'redo')[0].enabled, true);
  assert.equal(byId(menus, 'bold')[0].checked, true);
  assert.equal(byId(menus, 'studio:view:ctrl-mark')[0].checked, true);
  assert.equal(byId(menus, 'studio:table:cell-merge')[0].enabled, false);
  assert.equal(byId(menus, 'cut')[0].studio, 'edit:cut');
  // 하위 메뉴는 켜진 항목이 있는지로 본다. 비게 된 하위 메뉴는 없앤다.
  assert.equal(flat(menus[3].items).find((i) => i.label === '캡션').enabled, false);
});

test('entries of one command are told apart by their params', () => {
  const templates = all(buildMenus('hwp', STUDIO, t)).filter((i) => i.id.startsWith('studio:page:apply-hf-template'));
  assert.deepEqual(templates.map((i) => i.label), ['왼쪽 쪽 번호', '왼쪽 쪽 번호 (굵게)']);
  assert.equal(new Set(templates.map((i) => i.id)).size, 2);
  assert.deepEqual(parseStudioId(templates[1].id), {
    command: 'page:apply-hf-template',
    params: { applyTo: '0', isHeader: 'true', templateId: '6' },
  });
  assert.deepEqual(parseStudioId('studio:page:break'), { command: 'page:break' });
  assert.equal(parseStudioId('app:save'), null);
});

test('studio mnemonic letters are dropped from labels', () => {
  const model = [menu('edit', [
    cmd('edit:find-replace', { label: '찾아 바꾸기(E)' }),
    cmd('edit:goto', { label: '찾아가기 (G)' }),
    sub('지우기(E)...', [cmd('table:delete', { label: '줄/칸 지우기(E)...' })]),
    cmd('edit:other', { label: '표 (A4)' }),
  ])];
  const labels = flat(buildMenus('hwp', model, t).find((m) => m.id === 'edit').items).map((i) => i.label);
  for (const want of ['찾아 바꾸기', '찾아가기', '지우기...', '줄/칸 지우기...', '표 (A4)']) assert.ok(labels.includes(want), want);
});

test('a starting or failed HWP editor keeps app items and drops studio items', () => {
  const menus = buildMenus('hwp', null, t);
  assert.ok(all(menus).every((i) => !i.id.startsWith('studio:')));
  for (const id of ['app:new', 'app:open', 'app:save', 'toggle-side', 'about']) assert.equal(byId(menus, id)[0].enabled, true, id);
  for (const id of ['undo', 'bold', 'insert-table', 'cut']) assert.equal(byId(menus, id)[0].enabled, false, id);
  for (const id of ['page', 'table', 'tool']) assert.deepEqual(ids(menus, id), []);
});

test('office and home items do not depend on studio', () => {
  const menus = buildMenus('office', STUDIO, t);
  assert.ok(all(menus).every((i) => i.enabled && !i.studio && !i.id.startsWith('studio:')));
  assert.ok(!ids(menus, 'insert').includes('insert-footer'));
});

test('no accelerator for studio commands; the Mac keeps accelerator items usable', () => {
  const menus = buildMenus('hwp', STUDIO, t);
  assert.ok(all(menus).filter((i) => i.id.startsWith('studio:')).every((i) => !i.accel));
  const mac = forMac(menus);
  assert.ok(!mac.some((m) => m.id === 'help'));
  assert.equal(byId(mac, 'undo')[0].enabled, true);
  assert.equal(byId(mac, 'studio:table:cell-merge')[0].enabled, false);
  assert.equal(byId(mac, 'cut')[0].system, 'cut');
});

test('a late answer for another tab is ignored and an unchanged model is not redrawn', async () => {
  let tab = 'a';
  let value = 'menu of a';
  const gates = [];
  const applied = [];
  const r = menuRefresher({
    delayMs: 0,
    target: () => tab,
    read: () => new Promise((resolve) => gates.push(() => resolve(value))),
    apply: (v) => applied.push(v),
  });
  const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
  r.request();
  await tick();
  tab = 'b';
  gates.shift()();
  await tick();
  assert.deepEqual(applied, []);

  value = 'menu of b';
  for (let i = 0; i < 2; i += 1) {
    r.request();
    await tick();
    gates.shift()();
    await tick();
  }
  assert.deepEqual(applied, ['menu of b']);
  r.forget();
  r.request();
  await tick();
  gates.shift()();
  await tick();
  assert.equal(applied.length, 2);
});

test('구글 항목은 연동이 든 빌드에만 보인다', () => {
  const ids = (google) => buildMenus('office', null, t, google).flatMap((m) => m.items).filter(Boolean).map((i) => i.id);
  assert.ok(!ids(false).some((id) => id.startsWith('app:google')));
  assert.deepEqual(ids(true).filter((id) => id.startsWith('app:google')), ['app:google-open', 'app:google-upload', 'app:google-sign-out']);
});
