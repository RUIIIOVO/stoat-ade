'use strict';
const $ = (s) => document.querySelector(s),
  $$ = (s) => Array.from(document.querySelectorAll(s));
const app = $('#app'),
  overlay = $('#overlay'),
  root = document.documentElement;
const phone = matchMedia('(max-width:760px)');
const dark = matchMedia('(prefers-color-scheme:dark)');
const escapeHTML = (v) =>
  String(v ?? '').replace(
    /[&<>"']/g,
    (ch) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch],
  );
const e = escapeHTML;
const icon = (name, cls = '') =>
  `<svg aria-hidden="true" class="ic i-${name} ${cls}"><use href="#i-${name}"/></svg>`;
const brand = () => '<img class="mark" src="assets/stoat.png" width="28" height="28" alt="">';
const tip = (txt) => `aria-label="${e(txt)}" data-tip="${e(txt)}"`;
const op = (act, content, cls = '', hint = '', extra = '') =>
  `<button type="button" data-act="${e(act)}" class="${cls}" ${hint ? tip(hint) : ''} ${extra}>${content}</button>`;
const ib = (act, name, hint, cls = '', extra = '') => op(act, icon(name), 'iconBtn ' + cls, hint, extra);
const text = (s) => `<span class="trim">${e(s)}</span>`;
const newId = () => String(++serial);
let serial = 100;
const systemKeys = {
  focusSwitch: '⌘E',
  focusEditor: '⌘L',
  paneLeft: '⌥⌘←',
  paneRight: '⌥⌘→',
  paneUp: '⌥⌘↑',
  paneDown: '⌥⌘↓',
  prevAgent: '⌘[',
  nextAgent: '⌘]',
  prev: '⌃⇧Tab',
  next: '⌃Tab',
  search: '⌘K',
  codex: '',
  claude: '',
  pi: '',
  terminal: '',
  focusTree: '',
  nextPane: '',
  space: '⌘N',
  new: '⌘T',
  right: '⌘D',
  down: '⇧⌘D',
  zoom: '⇧⌘Enter',
  close: '⌘W',
  toggle: '⌘B',
  settings: '⌘,',
  view: '⇧⌘J',
};
const settingsKey = 'stoat.design.v2';
const defaults = {
  theme: 'light',
  language: 'zh',
  body: 16,
  terminal: 14,
  spacing: 1.5,
  ligatures: false,
  cursor: 'block',
  confirm: true,
  restore: true,
  autoFocusInput: true,
  enter: 'Enter',
  start: 'gui',
  shortcuts: { ...systemKeys },
  tunnel: false,
};
function read(key) {
  try {
    return JSON.parse(localStorage.getItem(key) || 'null');
  } catch {
    return null;
  }
}
function save(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {}
}
const demo = location.hash.includes('scene=');
const storedPreferences = demo ? null : read(settingsKey);
const pref = {
  ...defaults,
  ...storedPreferences,
  shortcuts: { ...systemKeys },
};
// 旧版记录过的按键（包括主动清空的绑定）优先于新增默认值。
const existing = { ...storedPreferences?.shortcuts };
if (storedPreferences?.autoFocusInput === undefined && existing.focusEditor === '') delete existing.focusEditor;
// 兼容原先的新建按键，不再为同一个搜索框显示第二项设置。
const createPrefix = () => {
  const key = existing.commands ?? '⌘J';
  return Object.values(pref.shortcuts).includes(key) ? '' : key;
};
const arrowLabels = { ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓' };
const taken = new Set();
for (const [id, key] of Object.entries(existing)) {
  if (!Object.hasOwn(systemKeys, id)) continue;
  pref.shortcuts[id] = key.replace(/Arrow(Left|Right|Up|Down)$/, name => arrowLabels[name]);
  taken.add(pref.shortcuts[id]);
}
for (const [id, key] of Object.entries(systemKeys)) {
  if (key && !Object.hasOwn(existing, id) && taken.has(key)) pref.shortcuts[id] = '';
}
const en = () =>
  pref.language === 'en' || (pref.language === 'auto' && !navigator.language.startsWith('zh'));
const t = (zh, eng) => (en() ? eng : zh);
const keyName = () => ({
  focusSwitch: t('在侧栏和主区域间切换焦点', 'Switch focus between sidebar and content'),
  focusEditor: t('聚焦输入框', 'Focus message input'),
  paneLeft: t('聚焦左侧窗格', 'Focus pane to the left'),
  paneRight: t('聚焦右侧窗格', 'Focus pane to the right'),
  paneUp: t('聚焦上方窗格', 'Focus pane above'),
  paneDown: t('聚焦下方窗格', 'Focus pane below'),
  prevAgent: t('上一个智能体', 'Previous agent'),
  nextAgent: t('下一个智能体', 'Next agent'),
  prev: t('上一个标签页', 'Previous tab'),
  next: t('下一个标签页', 'Next tab'),
  search: t('搜索', 'Search'),
  codex: t('新建 Codex 对话', 'New Codex chat'),
  claude: t('新建 Claude Code 对话', 'New Claude Code chat'),
  pi: t('新建 Pi 对话', 'New Pi chat'),
  terminal: t('新建终端', 'New terminal'),
  focusTree: t('聚焦侧栏', 'Focus sidebar'),
  nextPane: t('下一个窗格', 'Next pane'),
  space: t('新建工作空间', 'New workspace'),
  new: t('新建标签页', 'New tab'),
  right: t('向右分屏', 'Split right'),
  down: t('向下分屏', 'Split down'),
  zoom: t('放大或还原窗格', 'Zoom or restore'),
  close: t('关闭窗格', 'Close pane'),
  toggle: t('切换侧边栏', 'Toggle sidebar'),
  settings: t('打开设置', 'Open settings'),
  view: t('切换对话与终端', 'Toggle conversation view'),
});
const shortcut = (id, label) => [label || keyName()[id], pref.shortcuts[id]].filter(Boolean).join('  ');
const agents = { codex: 'Codex', claude: 'Claude Code', pi: 'Pi' };
const program = { ...agents, terminal: 'zsh' };
const createKinds = Object.keys(program);
function shortcutText(key) {
  const order = createKinds.indexOf(key);
  return pref.shortcuts[key] || (order >= 0 && createPrefix()
    ? createPrefix() + ' → ' + (order + 1) : '');
}
const progIcon = (k) => (k === 'terminal' ? 'terminal' : k);
const displayName = (k) => (k === 'terminal' ? t('终端', 'Terminal') : program[k]);
const models = {
  codex: ['GPT-5.4', 'GPT-5.3-Codex', 'GPT-5.4 mini'],
  claude: ['Sonnet', 'Opus', 'Haiku'],
  pi: ['GPT-5.4', 'Claude Sonnet', 'Gemini Flash'],
};
const levels = () => [t('低', 'Low'), t('中等', 'Medium'), t('高', 'High'), t('很高', 'Extra high')];
const localName = (h) => (h.id === 'local' ? t('本机', 'Local') : h.name);
let hosts = [
  { id: 'local', name: '本机', address: 'localhost', online: true, agent: 'codex' },
  { id: 'mini', name: 'Mac mini', address: 'studio@mini.local', online: true, agent: 'codex' },
  { id: 'dev', name: 'Dev Linux', address: 'dev@build.local', online: false, agent: 'claude' },
];
let spaces = [],
  panes = {},
  active = 'a',
  zoom = '',
  collapsed = false,
  drawer = false,
  settings = '',
  record = '',
  devices = ['iPhone 16 Pro'];
const hiddenHosts = new Set(),
  hiddenSpaces = new Set(),
  expandedLists = new Set();
const offline = (id) => !host(id).online;
const host = (id) => hosts.find((h) => h.id === id);
const ws = (id) => spaces.find((s) => s.id === id);
const spaceOf = (id) => ws(panes[id]?.space);
const hostOf = (id) => host(spaceOf(id).host);
const leaf = (id) => ({ id });
const branch = (axis, a, b) => ({ axis, a, b, ratio: 0.5, uid: newId() });
const leaves = (n) => (n.id ? [n.id] : [...leaves(n.a), ...leaves(n.b)]);
const tabOf = (id) => spaceOf(id)?.tabs.find((n) => leaves(n).includes(id));
const branchById = (n, uid) =>
  n.id ? null : n.uid === uid ? n : branchById(n.a, uid) || branchById(n.b, uid);
function replace(n, id, value) {
  if (n.id) return n.id === id ? value : n;
  const a = replace(n.a, id, value),
    b = replace(n.b, id, value);
  return a && b ? { ...n, a, b } : a || b;
}
function makeSpace(id, host, path) {
  const s = { id, host, path, name: path.split('/').filter(Boolean).pop() || '/', tabs: [], last: '' };
  spaces.push(s);
  return s;
}
function makePane(s, kind = 'codex', title = '', id = newId(), mode) {
  const p = {
    id,
    space: s.id,
    kind,
    title: title || (kind === 'terminal' ? 'zsh' : t('新对话', 'New chat')),
    mode: kind === 'terminal' ? 'shell' : mode || pref.start,
    model: models[kind]?.[0],
    visited: 0,
    level: 2,
    messages: [],
    history: [],
    command: '',
    draft: '',
    files: [],
    path: s.path,
    status: 'idle',
  };
  panes[id] = p;
  return p;
}
function examples() {
  const a = makeSpace('stoat', 'local', '~/Code/stoat-ade'),
    b = makeSpace('web', 'local', '~/Code/website');
  const remote = makeSpace('remote', 'mini', '~/Projects/stoat-ade'),
    other = makeSpace('server', 'dev', '~/services/api');
  const c = makePane(a, 'codex', '分屏与会话恢复', 'a', 'gui');
  c.status = 'done';
  c.messages = [
    { role: 'user', body: '帮我检查一下分屏后的焦点切换。' },
    {
      role: 'reply',
      trace: 'cargo test -p workspace focus',
      body: '三个用例都通过了。新窗格会自动获得焦点，关闭后焦点回到相邻窗格。',
      files: ['src/pane.rs', 'tests/focus.rs'],
    },
    { role: 'user', body: '断开 SSH 再连回来呢？' },
    { role: 'reply', body: '会回到断开前的窗格。还没发出的草稿也会保留。' },
  ];
  const z = makePane(a, 'terminal', 'zsh', 'z');
  z.history = [
    { cmd: 'git status --short', out: ' M src/pane.rs\n M tests/focus.rs' },
    {
      cmd: 'cargo test -p workspace focus',
      out: 'running 3 tests\ntest focus_after_split ... ok\ntest focus_after_close ... ok\ntest focus_after_reconnect ... ok\n\ntest result: ok. 3 passed; 0 failed',
    },
  ];
  const g = makePane(a, 'claude', '侧边栏交互', 'g', 'gui');
  g.status = 'done';
  g.messages = [
    { role: 'user', body: '把会话放到对应的目录下。' },
    { role: 'reply', body: '已按主机和目录整理会话。点击会话会定位到原窗格。' },
  ];
  a.tabs = [branch('x', leaf('a'), leaf('z')), leaf('g')];
  a.last = 'a';
  const f = makePane(b, 'pi', '首页排版', 'f', 'gui');
  f.messages = [
    { role: 'user', body: '预览一下首页。' },
    { role: 'reply', body: '需要启动本地预览服务。' },
  ];
  f.status = 'waiting';
  f.pending = 'npm run dev';
  b.tabs = [leaf('f')];
  b.last = 'f';
  const r = makePane(remote, 'codex', '构建 macOS 客户端', 'r', 'gui');
  r.messages = [
    { role: 'user', body: '在这台 Mac 上构建桌面端。' },
    { role: 'reply', trace: 'cargo build --release', body: '正在编译桌面端。' },
  ];
  r.status = 'running';
  r.sample = true;
  const rz = makePane(remote, 'terminal', 'zsh', 'rz');
  rz.history = [
    { cmd: 'hostname', out: 'mini.local' },
    { cmd: 'pwd', out: '/Users/studio/Projects/stoat-ade' },
  ];
  remote.tabs = [branch('x', leaf('r'), leaf('rz'))];
  remote.last = 'r';
  makePane(other, 'claude', '服务日志', 'log', 'gui');
  other.tabs = [leaf('log')];
  other.last = 'log';
  const now = Date.now();
  for (const p of Object.values(panes)) {
    p.messages.forEach((m, i) => { m.timestamp = now - (p.messages.length - i) * 60000; });
  }
}
examples();
const snapshotKey = settingsKey + '.workspace';
const saved = demo ? null : read(snapshotKey);
if (pref.restore && saved) {
  ({ hosts, spaces, panes, active, serial, devices } = saved);
  for (const p of Object.values(panes)) {
    // 兼容旧工作区，未结束的模拟回复无法在刷新后继续。
    if (!p.status) {
      const last = p.messages.at(-1);
      if (p.approval) {
        p.status = 'waiting';
        p.pending ||= 'npm run dev';
      } else if (p.run) p.status = 'running';
      else p.status = last?.role === 'reply' && last.body && !['已停止', 'Stopped'].includes(last.body) ? 'done' : 'idle';
      delete p.run;
      delete p.approval;
      delete p.unread;
    }
    if (p.status !== 'waiting') delete p.pending;
    if (!p.sample && p.status === 'running') p.status = 'idle';
  }
  if (hosts.length > 1) for (const id of saved.hiddenHosts || []) hiddenHosts.add(id);
  for (const id of saved.hiddenSpaces || []) hiddenSpaces.add(id);
  for (const id of saved.expandedLists || []) expandedLists.add(id);
}
for (const h of hosts) {
  if (!h.online && (!active || hostOf(active) !== h)) hiddenHosts.add(h.id);
}
function persist() {
  if (demo) return;
  save(settingsKey, pref);
  save(snapshotKey, pref.restore ? {
    hosts, spaces, panes, active, serial, devices,
    hiddenHosts: [...hiddenHosts], hiddenSpaces: [...hiddenSpaces], expandedLists: [...expandedLists],
  } : null);
}
function theme() {
  root.dataset.theme = pref.theme === 'auto' ? (dark.matches ? 'dark' : 'light') : pref.theme;
  root.lang = en() ? 'en' : 'zh-CN';
  root.style.setProperty('--chat', pref.body + 'px');
  root.style.setProperty('--term', pref.terminal + 'px');
  root.style.setProperty('--leading', pref.spacing);
  root.dataset.cursor = pref.cursor;
  root.classList.toggle('liga', pref.ligatures);
}
function appendTab(s, kind) {
  const p = makePane(s, kind || host(s.host).agent);
  s.tabs.push(leaf(p.id));
  return p.id;
}
function activate(id, keepZoom = false) {
  if (!panes[id]) return;
  const s = spaceOf(id);
  active = id;
  s.last = id;
  if (!keepZoom) zoom = '';
  hiddenHosts.delete(s.host);
  hiddenSpaces.delete(s.id);
  drawer = false;
  settings = '';
  panes[id].visited = Date.now();
}
function insertSplit(id, axis, kind) {
  if (!panes[id] || !hostOf(id).online) return;
  const base = panes[id],
    s = spaceOf(id);
  const p = makePane(
    s,
    kind || base.kind,
    '',
    newId(),
    !kind || kind === base.kind ? base.mode : undefined,
  );
  p.path = base.path;
  if (p.kind === base.kind) {
    p.model = base.model;
    p.level = base.level;
  }
  s.tabs = s.tabs.map((n) => replace(n, id, branch(axis, leaf(id), leaf(p.id))));
  activate(p.id);
}
function removePane(id) {
  const s = spaceOf(id),
    i = s.tabs.indexOf(tabOf(id)),
    before = leaves(s.tabs[i]);
  const sibling = (node) => {
    if (node.id) return null;
    if (node.a.id === id) return leaves(node.b)[0];
    if (node.b.id === id) return leaves(node.a).at(-1);
    return sibling(node.a) || sibling(node.b);
  };
  const adjacent = sibling(s.tabs[i]);
  s.tabs = s.tabs.map((n) => replace(n, id, null)).filter(Boolean);
  delete panes[id];
  s.last = adjacent || (s.tabs.length ? leaves(s.tabs[Math.min(i, s.tabs.length - 1)])[0] : '');
  if (zoom === id) zoom = '';
  if (active === id) {
    active = '';
    const sameHost = spaces.find((v) => v.host === s.host && v.tabs.length);
    const nearest =
      s.last || sameHost?.last || spaces.find((v) => v.tabs.length && host(v.host).online)?.last;
    if (nearest) activate(nearest);
  }
}
function currentIDs() {
  if (!active) return [];
  return leaves(tabOf(active));
}
function beginNew(s, kind) {
  const from = panes[active];
  const id = appendTab(s, kind);
  if (from?.space === s.id) panes[id].path = from.path;
  activate(id);
  renderSelected(id);
}

// 只在设计稿的长列表场景中添加会话，不写入用户工作区。
function manySessions() {
  const projects = [ws('stoat'), ws('web'), ws('remote'), makeSpace('ios', 'mini', '~/Projects/stoat-ios')];
  const kinds = Object.keys(agents);
  const topics = [
    '键盘导航', '会话恢复', '空状态文案', '远程连接', '搜索结果排序', '文件预览',
    '断线重连', '深色主题', '多语言布局', '通知设置', '输入框焦点', '审批记录',
  ];
  for (const [i, s] of projects.entries()) {
    for (const [j, topic] of topics.entries()) {
      const p = makePane(s, kinds[(i + j) % kinds.length], topic);
      s.tabs.push(leaf(p.id));
    }
  }
  panes.r.receivedAt = 2;
  panes.g.receivedAt = 1;
  panes.a.draft = '帮我确认一下最新的构建结果。';
}
