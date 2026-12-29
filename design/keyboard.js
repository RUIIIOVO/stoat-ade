'use strict';

// 重绘后按控件标识恢复焦点，避免对 DOM 顺序和会话名称的依赖。
let settingsOrigin;
function savedFocus(el) {
  if (!el || !app.contains(el)) return null;
  for (const attr of ['data-act', 'data-select', 'data-draft', 'data-command', 'id']) {
    const value = el.getAttribute(attr);
    if (!value) continue;
    return {
      selector: '[' + attr + '="' + CSS.escape(value) + '"]',
      start: el.selectionStart, end: el.selectionEnd,
    };
  }
  return null;
}
function restoreFocus(where) {
  if (!where) return false;
  const node = app.querySelector(where.selector);
  if (!node || node.disabled || node.closest('[inert]')) return false;
  node.focus({ preventScroll: true });
  if (where.start != null) node.setSelectionRange(where.start, where.end);
  return document.activeElement === node;
}

// 新建操作优先使用键盘正在浏览的目录，不必先切换会话。
function focusedSpace() {
  const directory = document.activeElement?.closest('[data-space]');
  return ws(directory?.dataset.space) || spaceOf(active);
}
function createIn(s, kind) {
  if (s && host(s.host).online) beginNew(s, kind);
  else spaceDialog('local', kind);
}
function openSession(id) {
  markResultRead(id);
  activate(id);
  renderSelected(id);
  $('[data-active=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}
// 草稿和终端各自记住选区。输入内容发生变化时使用新文本的末尾。
const editorPositions = new WeakMap();
function rememberEditor(el) {
  const id = el?.dataset?.draft || el?.dataset?.command;
  const p = panes[id];
  if (!p || !id) return;
  editorPositions.set(p, {
    value: el.value, start: el.selectionStart, end: el.selectionEnd,
    direction: el.selectionDirection, scrollTop: el.scrollTop, scrollLeft: el.scrollLeft,
  });
}
document.addEventListener('focusout', (ev) => rememberEditor(ev.target));

function focusCurrent() {
  if (drawer) {
    drawer = false;
    render();
  }
  if (active) focusEditor(active);
  else $('.empty [data-act^="space:"]')?.focus();
}
function focusTree() {
  const s = spaceOf(active);
  if (s) {
    hiddenHosts.delete(s.host);
    hiddenSpaces.delete(s.id);
  }
  if (!$('.sidebar')) {
    drawer = true;
    render();
  } else if (active && !$('.session.selected')) refreshTree();
  const row = $('.session.selected .treeLabel') || $('.tree .treeLabel') || $('.addWorkspace') || $('.railSearch');
  row?.focus({ preventScroll: true });
  row?.scrollIntoView({ block: 'nearest' });
}
function switchFocus() {
  if (drawer || document.activeElement?.closest('.sidebar')) focusCurrent();
  else focusTree();
}

let previousSetting;
function settingsKeys(ev, action) {
  if (!settings || phone.matches) return false;
  const inNav = ev.target.matches('.settingLink');
  const focusContent = () => {
    if (previousSetting?.section === settings && restoreFocus(previousSetting.control)) return;
    $('.settingsInner > :not(header) :is(button,select,input,textarea):not(:disabled)')?.focus();
  };
  if (['focusSwitch', 'focusTree', 'focusEditor'].includes(action)) {
    if (!ev.repeat) {
      if (action === 'focusEditor' || (action === 'focusSwitch' && inNav)) {
        focusContent();
      } else {
        if (!inNav) previousSetting = ev.target.closest('.settingsBody')
          ? { section: settings, control: savedFocus(ev.target) } : null;
        $('.settingLink.selected')?.focus();
      }
    }
    return true;
  }
  if (!inNav || ev.metaKey || ev.ctrlKey || ev.altKey || ev.shiftKey) return false;
  const links = $$('.settingLink');
  const index = links.indexOf(ev.target);
  if (ev.key === 'ArrowRight') {
    if (!ev.target.classList.contains('selected')) ev.target.click();
    focusContent();
    return true;
  }
  const next = {
    ArrowUp: (index + links.length - 1) % links.length,
    ArrowDown: (index + 1) % links.length,
    Home: 0,
    End: links.length - 1,
  }[ev.key];
  if (next === undefined) return false;
  links[next].click();
  $('.settingLink.selected')?.focus();
  return true;
}

function focusPane(id) {
  if (!id || id === active) return id && shouldFocusInput(id) && focusCurrent();
  const enlarged = !!zoom;
  markResultRead(id);
  if (drawer || enlarged || phone.matches) {
    activate(id);
    if (enlarged && !phone.matches) zoom = id;
    renderSelected(id);
  } else {
    focusOnly(id);
    if (shouldFocusInput(id)) focusEditor(id);
    else document.activeElement?.blur();
  }
  $('[data-active=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}
function movePane() {
  const ids = currentIDs();
  if (ids.length) focusPane(ids[(ids.indexOf(active) + 1) % ids.length]);
}

// 用分屏树还原每个窗格在布局中的边界，放大或单栏显示时也能按原方向移动。
function neighbor(direction) {
  const rects = new Map();
  function visit(n, left, top, right, bottom) {
    if (n.id) return rects.set(n.id, { left, top, right, bottom });
    if (n.axis === 'x') {
      const x = left + (right - left) * splitFraction(n);
      visit(n.a, left, top, x, bottom);
      visit(n.b, x, top, right, bottom);
    } else {
      const y = top + (bottom - top) * splitFraction(n);
      visit(n.a, left, top, right, y);
      visit(n.b, left, y, right, bottom);
    }
  }
  visit(tabOf(active), 0, 0, 1, 1);
  const from = rects.get(active);
  const opposite = { left: 'right', right: 'left', top: 'bottom', bottom: 'top' };
  const [a, b] = ['left', 'right'].includes(direction) ? ['top', 'bottom'] : ['left', 'right'];
  let best, overlap = 0;
  for (const [id, rect] of rects) {
    if (rect[opposite[direction]] !== from[direction]) continue;
    const common = Math.min(rect[b], from[b]) - Math.max(rect[a], from[a]);
    if (common > overlap || (common > 0 && common === overlap && (panes[id].visited || 0) > (panes[best].visited || 0))) {
      best = id;
      overlap = common;
    }
  }
  return best;
}
const focusDirections = { paneLeft: 'left', paneRight: 'right', paneUp: 'top', paneDown: 'bottom' };
function focusDirection(direction) {
  if (document.activeElement?.closest('.sidebar') || drawer) {
    if (direction === 'right') focusCurrent();
    return;
  }
  const id = active && neighbor(direction);
  if (id) focusPane(id);
  else if (direction === 'left') focusTree();
}
function cycleAgent(step) {
  const ids = hosts.filter(h => h.online).flatMap(h => spaces.filter(s => s.host === h.id)
    .flatMap(s => s.tabs.flatMap(leaves)));
  const from = ids.indexOf(active);
  for (let i = 1; i <= ids.length; i++) {
    const start = from < 0 && step < 0 ? 0 : from;
    const id = ids[(start + i * step + ids.length) % ids.length];
    if (panes[id].kind === 'terminal') continue;
    if (currentIDs().includes(id)) focusPane(id);
    else openSession(id);
    return;
  }
}

function searchActions(trigger, s) {
  const labels = keyName(), p = panes[active];
  const online = p && hostOf(active).online;
  const place = s && host(s.host).online ? [folderLabel(s), localName(host(s.host))].join(' · ') : '';
  const sections = {
    create: t('新建', 'Create'),
    nav: t('导航', 'Navigate'),
    pane: t('当前窗格', 'Current pane'),
    chat: t('当前对话', 'Conversation'),
    app: t('工作区', 'Workspace'),
  };
  const commands = [];
  const add = (group, glyph, label, run, aliases = '', binding = '', digit = '') => {
    const keys = pref.shortcuts[binding] || '';
    commands.push({
      group: 'action:' + group, heading: sections[group], glyph, label, run, keys, digit,
      location: group === 'create' ? place : '',
      index: [label, aliases, binding, keys, sections[group], '操作 action'].join(' ').toLowerCase(),
    });
  };
  function action(group, glyph, key, aliases = '') {
    add(group, glyph, labels[key], () => dispatch(key), aliases, key);
  }
  const paneAction = (key) => $('[data-act="' + key + ':' + active + '"]');
  const invoke = (key) => () => {
    if (drawer) toggleRail();
    paneAction(key)?.click();
    const pop = $('.popover');
    if (pop) (pop.querySelector('.i-check')?.closest('button') || pop.querySelector('button:not(:disabled)'))?.focus();
  };
  const openSettings = (key) => () => {
    settingAction('settings', key);
    if (key === 'keyboard') $('#findKey')?.focus();
  };
  createKinds.forEach((kind, n) => {
    add('create', progIcon(kind), labels[kind], () => createIn(s, kind),
      kind === 'terminal' ? 'zsh shell terminal 命令行' : 'chat ' + kind, kind, String(n + 1));
  });
  action('nav', 'sidebar', 'focusSwitch', '焦点 侧边栏 focus');
  action('nav', 'list-tree', 'focusTree', '侧栏 项目 sidebar tree');
  if (p) {
    action('nav', 'arrow-right', 'focusEditor', '输入 消息 命令 input');
    if (currentIDs().length > 1) {
      action('nav', 'columns-2', 'nextPane', '切换 pane');
      for (const [key, dir] of Object.entries(focusDirections)) {
        const arrow = { top: 'up', bottom: 'down' }[dir] || dir;
        action('nav', 'arrow-' + arrow, key, '焦点 focus');
      }
    }
    action('nav', 'arrow-up', 'prevAgent', '切换 agent');
    action('nav', 'arrow-down', 'nextAgent', '切换 agent');
    if (spaceOf(active).tabs.length > 1) action('nav', 'arrow-left', 'prev', '切换 previous tab');
    if (spaceOf(active).tabs.length > 1) action('nav', 'arrow-right', 'next', '切换 next tab');
    if (online) {
      add('pane', 'columns-2', t('选择分屏方式', 'Choose split'), invoke('splitMenu'), 'split 向右 向下');
      action('pane', 'columns-2', 'right', 'split right');
      action('pane', 'rows', 'down', 'split down');
      if (p.kind !== 'terminal') action('pane', 'terminal', 'view', '界面 cli gui view');
    } else {
      add('pane', 'wifi', t('重新连接', 'Reconnect'), () => settingAction('connect', hostOf(active).id), '重连');
    }
    if (!phone.matches && currentIDs().length > 1) action('pane', 'expand', 'zoom', '全屏 放大');
    if (!phone.matches && !zoom && currentIDs().length > 1) {
      add('pane', 'sliders', t('调整分屏比例', 'Resize split'), () => {
        if (drawer) toggleRail();
        const split = $('[data-active="true"]')?.closest('.split');
        split?.querySelector(':scope > .handle')?.focus();
        notice(t('方向键调整，回车平分，Esc 返回', 'Arrows resize · Enter balances · Esc returns'));
      }, 'resize size 大小 宽度');
    }
    add('pane', 'pencil', t('重命名会话', 'Rename session'), () => rename(active), '改名 rename');
    action('pane', 'x', 'close', 'close');
    if (online && p.status === 'running') add('chat', 'stop', t('停止任务', 'Stop task'), invoke('stop'), 'stop 中断');
    if (online && p.pending) {
      add('chat', 'shield-check', t('查看待审批操作', 'Review pending approval'), focusCurrent, '允许 拒绝 审批 approve');
    }
    if (online && p.mode === 'gui') {
      add('chat', 'cpu', t('选择模型', 'Choose model'), invoke('model'), '切换 model');
      add('chat', 'sliders', t('推理强度', 'Reasoning effort'), invoke('level'), 'effort');
      add('chat', 'at-sign', t('发送给智能体', 'Send to agent'), () => sessionPicker(trigger, p), '收件人 转发 peer agent');
      add('chat', 'paperclip', t('添加文件', 'Attach files'), () => attachFile(active), '附件 attach');
    }
  }
  add('app', 'folder-plus', labels.space, () => spaceDialog(s && host(s.host).online ? s.host : 'local'), '打开目录 folder', 'space');
  if (s) add('app', 'folder', t('重命名目录', 'Rename folder'), () => rename(s.id, true), '项目 rename');
  action('app', 'sidebar', 'toggle', '展开 收起 sidebar');
  action('app', 'settings', 'settings', 'settings');
  for (const [key, [glyph, label]] of Object.entries(categories())) {
    add('app', glyph, label, openSettings(key), '设置 settings ' + key + (key === 'hosts' ? ' ssh' : ''));
  }

  return commands;
}

// 目录树使用方向键，Tab 仍可直接访问每行的操作按钮。
function treeKeys(ev) {
  const item = ev.target;
  if (!item.closest('.tree') || ev.metaKey || ev.ctrlKey || ev.altKey) return false;
  const main = item.closest('.treeRow')?.querySelector('.treeLabel') || item;
  const rows = $$('.tree .treeLabel, .tree .moreSessions, .tree .addWorkspace');
  const n = rows.indexOf(main);
  if (n < 0) return false;
  const key = ev.key, folder = item.closest('[data-space]'), session = item.closest('[data-node]');
  const parent = item.closest('.parent'), hostRow = item.closest('.hostRow');
  const focusRow = (row) => {
    row?.focus({ preventScroll: true });
    row?.scrollIntoView({ block: 'nearest' });
  };
  if (key === 'ArrowDown' || key === 'ArrowUp') {
    focusRow(rows[n + (key === 'ArrowDown' ? 1 : -1)]);
  } else if (key === 'Home' || key === 'End') {
    focusRow(key === 'Home' ? rows[0] : rows.at(-1));
  } else if (key === 'ArrowLeft') {
    if (item !== main) focusRow(main);
    else if (main.getAttribute('aria-expanded') === 'true') main.click();
    else if (session || main.matches('.moreSessions')) focusRow(folder?.querySelector('.parent .treeLabel'));
    else if (parent) focusRow(parent.closest('.hostGroup')?.querySelector('.hostRow .treeLabel'));
  } else if (key === 'ArrowRight') {
    if (main.getAttribute('aria-expanded') === 'false') main.click();
    else if (session) focusRow(session.querySelector('.rowAction'));
    else if (parent) focusRow(folder.querySelector('.session .treeLabel') || parent.querySelector('.rowAction'));
    else if (hostRow) focusRow(hostRow.closest('.hostGroup').querySelector('.parent .treeLabel') ||
      hostRow.querySelector('.rowAction,.reconnect'));
  } else if (key === '+' || key === '=') {
    (folder?.querySelector('.createTab') || hostRow?.querySelector('.rowAction'))?.click();
  } else if (key === 'ContextMenu' || (ev.shiftKey && key === 'F10') || key === 'F2') {
    if (key === 'F2' && (session || folder)) rename(session?.dataset.node || folder.dataset.space, !session);
    else if (session) session.querySelector('.rowAction').click();
    else if (folder) folderMenu(main, folder.dataset.space);
    else return false;
  } else return false;
  ev.preventDefault();
  return true;
}

function folderMenu(trigger, id, point) {
  menu(trigger, option('newMenu:' + id, 'plus', keyName().new, '', offline(ws(id).host)) +
    option('renameDir:' + id, 'pencil', t('重命名', 'Rename')), '', point);
}

function menuKeys(ev, pop) {
  const options = $$('.popover button:not(:disabled)');
  const current = options.indexOf(document.activeElement);
  const key = ev.key;
  let next;
  if (pop.classList.contains('newTabMenu') && /^[1-4]$/.test(key) && !ev.metaKey && !ev.ctrlKey && !ev.altKey) {
    ev.preventDefault();
    if (!ev.repeat) options[Number(key) - 1]?.click();
    return;
  }
  if (key === 'Home') next = 0;
  else if (key === 'End') next = options.length - 1;
  else if (key === 'Enter' && current < 0) {
    ev.preventDefault();
    if (!ev.repeat) (pop.querySelector('.i-check')?.closest('button') || options[0])?.click();
    return;
  } else if (pop.classList.contains('splitPicker') && key.startsWith('Arrow')) {
    if (current < 0) next = key === 'ArrowUp' ? options.length - 2 : key === 'ArrowRight' ? 1 : 0;
    else if (key === 'ArrowLeft' || key === 'ArrowRight') next = current - current % 2 + Number(key === 'ArrowRight');
    else next = current + (key === 'ArrowDown' ? 2 : -2);
  } else if (key === 'ArrowUp' || key === 'ArrowDown' || key === 'Tab') {
    const step = key === 'ArrowUp' || ev.shiftKey ? -1 : 1;
    next = current < 0 ? (step < 0 ? options.length - 1 : 0) : current + step;
  } else return;
  ev.preventDefault();
  options[(next + options.length) % options.length]?.focus();
}
