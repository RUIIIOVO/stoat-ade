'use strict';
function hasResult(p) {
  return p.status === 'done' || p.status === 'error';
}
function markResultRead(id) {
  const p = panes[id];
  if (!hasResult(p) || p.resultRead || !hostOf(id).online) return;
  p.resultRead = true;
  // 有些入口只切换焦点，不重绘工作区。同步更新当前行及其提示文字。
  const row = $('[data-node="' + id + '"]');
  if (row) row.outerHTML = sessionRow(id);
  persist();
}
function sessionStatus(p) {
  if (!hostOf(p.id).online) return { label: t('离线', 'Offline'), mark: '' };
  if (hasResult(p) && p.resultRead) return { label: '', mark: '' };
  const label = {
    done: t('已完成', 'Completed'),
    error: t('报错', 'Error'),
    running: t('执行中', 'Running'),
    waiting: t('等待输入', 'Waiting for input'),
  }[p.status];
  if (!label) return { label: '', mark: '' };
  const mark = p.status === 'running'
    ? `<span class="sessionSpinner spin" aria-hidden="true"></span>`
    : `<span class="sessionDot ${p.status}" aria-hidden="true"></span>`;
  return { label, mark };
}
function nodeIcon(glyph) {
  return `<span class="nodeIcon">${icon(glyph)}</span>`;
}
function sessionRow(id) {
  const p = panes[id], on = id === active;
  const { label, mark } = sessionStatus(p);
  const actions = t('会话操作', 'Session actions');
  const actionIcon = mark + icon('more-horizontal');
  const detail = [p.title, label].filter(Boolean).join(' · ');
  return `<div class="session treeRow ${on ? 'selected' : ''}" data-node="${id}">
    ${op('go:' + id, icon(progIcon(p.kind)) + text(p.title), 'treeLabel', detail, 'aria-current="' + on + '"')}
    ${op('sessionMenu:' + id, actionIcon,
      'iconBtn rowAction' + (mark ? ' flags' : ''), '',
      `aria-label="${e([detail, actions].join(' · '))}" data-tip="${e(mark ? label + ' · ' + actions : actions)}" aria-haspopup="true"`)}
  </div>`;
}
const visibleSessions = 5;
function projectSessions(s) {
  const ids = s.tabs.flatMap(leaves);
  if (ids.length <= visibleSessions + 1) return ids.map(sessionRow).join('');

  // 搜索定位到折叠区的会话时，保留原顺序和当前项。
  const expanded = expandedLists.has(s.id);
  const visible = expanded ? ids : ids.slice(0, visibleSessions);
  if (!expanded && ids.includes(active) && !visible.includes(active)) visible[visible.length - 1] = active;
  const rest = ids.length - visibleSessions;
  const label = expanded ? t('收起列表', 'Show less') : t('另有 ' + rest + ' 个会话', 'Show ' + rest + ' more');
  return visible.map(sessionRow).join('') + op('moreSessions:' + s.id,
    icon(expanded ? 'chevron-up' : 'chevron-down', 'small') + label, 'moreSessions',
    '', 'aria-expanded="' + expanded + '"');
}
function projectRow(s) {
  const folded = hiddenSpaces.has(s.id);
  const rows = folded ? '' : projectSessions(s);
  return `<div class="project" data-space="${s.id}">
    <div class="treeRow parent">
      ${op('fold:' + s.id, nodeIcon(folded ? 'folder' : 'folder-open') + text(s.name), 'treeLabel', s.path, 'aria-expanded="' + !folded + '"')}
      ${host(s.host).online ? ib('newMenu:' + s.id, 'plus', t('新建标签页', 'New tab') + ' · ' + s.name,
        'rowAction createTab', 'aria-haspopup="true"') : ''}
    </div>${rows ? `<div class="sessions">${rows}</div>` : ''}
  </div>`;
}
function hostGroup(h) {
  const local = h.id === 'local', closed = hiddenHosts.has(h.id);
  const solo = local && hosts.length === 1;
  const projects = closed && !solo ? '' : spaces.filter((s) => s.host === h.id).map(projectRow).join('');
  if (solo) {
    const create = op('space:local', icon('folder-plus') + keyName().space + keyHint('space'), 'navItem addWorkspace');
    return `<section class="hostGroup solo">${projects}${create}</section>`;
  }
  const computer = local ? 'laptop' : h.online ? 'monitor' : 'cloud-off';
  const add = ib('space:' + h.id, 'folder-plus', t('新建工作空间', 'New workspace') + ' · ' + localName(h), 'rowAction');
  const reconnect = op('connect:' + h.id, t('重连', 'Reconnect'), 'reconnect',
    t('重新连接', 'Reconnect') + ' · ' + h.name);
  const hint = [h.name, h.address, !h.online && t('已断开', 'Disconnected')].filter(Boolean).join(' · ');
  return `<section class="hostGroup ${!h.online ? 'disconnected' : ''}">
    <div class="hostRow treeRow">
      ${op('hostFold:' + h.id, nodeIcon(computer) + text(localName(h)), 'treeLabel',
        local ? '' : hint, 'aria-expanded="' + !closed + '"')}
      ${h.online ? add : reconnect}
    </div>
    ${projects}
  </section>`;
}
function treeContent() {
  return hosts.map(hostGroup).join('');
}
function refreshTree() {
  const tree = $('.tree');
  if (!tree) return;
  const where = tree.contains(document.activeElement) ? savedFocus(document.activeElement) : null;
  const scroll = tree.scrollTop;
  tree.innerHTML = treeContent();
  tree.scrollTop = scroll;
  if (where && !restoreFocus(where)) $('.session.selected .treeLabel')?.focus();
}
function keyHint(key) {
  return pref.shortcuts[key] ? `<span class="end keyHint">${e(pref.shortcuts[key])}</span>` : '';
}
function sidebar() {
  const modal = isOverlayRail();
  return `<aside class="sidebar" ${modal ? 'role="dialog" aria-modal="true"' : ''} aria-label="${t('工作区导航', 'Workspace navigation')}">
    <div class="brand bar">${brand()}<b>Stoat</b>
      ${ib('toggle', phone.matches ? 'x' : 'sidebar', shortcut('toggle', t('收起侧边栏', 'Hide sidebar')), 'end')}
    </div>
    <div class="quickActions">
      ${op('quickChat', icon('square-pen') + t('新对话', 'New chat') + keyHint('new'), 'navItem')}
      ${op('search', icon('search') + keyName().search + keyHint('search'), 'navItem railSearch')}
    </div>
    <nav class="tree">${treeContent()}</nav>
    <footer>
      ${op('settings:home', icon('settings') + t('设置', 'Settings') + keyHint('settings'), 'navItem')}
    </footer>
  </aside>`;
}
function foldButton() {
  return isOverlayRail() || collapsed
    ? ib('toggle', phone.matches ? 'menu' : 'sidebar', shortcut('toggle', t('展开侧边栏', 'Show sidebar')), 'unfold')
    : '';
}
function paneTitle(p, small = false) {
  const h = hostOf(p.id),
    remote = h.id !== 'local',
    kind = p.kind;
  const name = kind === 'terminal' || small ? p.title : program[kind];
  const context = [remote && localName(h), small && kind !== 'terminal' && program[kind],
    small && spaceOf(p.id).name].filter(Boolean).join(' · ');
  const subtitle = context ? `<small class="${small ? '' : 'compactHost'}">${e(context)}</small>` : '';
  const menuButton = op(
    'paneMenu:' + p.id,
    icon(progIcon(kind)) +
      `<span class="paneText">${text(name)}${subtitle}</span>` +
      icon('chevron-down', 'small'),
    'paneName',
    [t('窗格操作', 'Pane actions'), name, remote && localName(h)].filter(Boolean).join(' · '),
  );
  const label = [context, kind !== 'terminal' && p.title].filter(Boolean).join(' · ');
  return menuButton + (!small && label
    ? `<span class="paneContext trim" title="${e(label)}">${e(label)}</span>` : '');
}
function viewButton(p) {
  if (!p || p.kind === 'terminal' || !hostOf(p.id).online) return '';
  const chat = p.mode === 'gui';
  return ib('view:' + p.id, chat ? 'terminal' : 'message-square',
    shortcut('view', chat ? t('切换为终端', 'Show terminal') : t('切换为对话', 'Show chat')));
}
function paneBar(p, first) {
  const id = p.id,
    online = hostOf(id).online;
  const zoomed = id === zoom;
  return `<header class="bar paneBar">
    ${first ? foldButton() : ''}${paneTitle(p)}
    <div class="barActions end">
      ${viewButton(p)}
      ${online ? ib('splitMenu:' + id, 'columns-2', t('分屏', 'Split pane')) : ''}
      ${currentIDs().length > 1 ? ib('zoom:' + id, zoomed ? 'shrink' : 'expand', shortcut('zoom', zoomed ? t('还原窗格', 'Restore pane') : t('放大窗格', 'Zoom pane'))) : ''}
      ${ib('close:' + id, 'x', shortcut('close'))}
    </div>
  </header>`;
}
function phoneBar(p) {
  return `<header class="bar phoneBar">${foldButton()}
    ${p ? paneTitle(p, true) : text('Stoat')}
    <div class="end barActions">
      ${viewButton(p)}
      ${p && currentIDs().length > 1 ? ib('pickPane:' + p.id, 'list-tree', t('切换窗格', 'Switch pane')) : ''}
      ${p ? (hostOf(p.id).online ? ib('splitMenu:' + p.id, 'columns-2', t('分屏', 'Split pane')) : '') : ib('space:local', 'plus', keyName().space)}
    </div>
  </header>`;
}
function message(m, i, p) {
  const mid = p.id + ':' + i;
  const time = m.timestamp ? new Date(m.timestamp).toTimeString().slice(0, 5) : '';
  const trace = m.trace
    ? `<details class="trace"><summary>${icon('terminal')}<code>${e(m.trace)}</code>${icon('chevron-right', 'small')}</summary><pre>${e(m.output || (p.kind === 'codex' && p.id === 'a' && panes.z?.history[1]?.out) || m.body)}</pre></details>`
    : '';
  const files = m.files
    ? `<div class="changes">${m.files.map((file, j) => op('diff:' + mid + ':' + j, icon('file-code') + text(file) + `<span class="delta">${j ? '+18' : '+12'}${j ? '' : '<span>−4</span>'}</span>`, 'file')).join('')}</div>`
    : '';
  const attached = m.attached
    ? `<div class="attachment">${icon('paperclip')}${text(m.attached)}</div>`
    : '';
  return `<article class="msg ${m.role}">${trace}${attached}<div class="prose">${e(m.body)}</div>${files}
    <span class="messageActions">
      ${ib('copy:' + mid, 'copy', m.role === 'user' ? t('复制消息', 'Copy message') : t('复制回复', 'Copy response'), 'copy')}
      ${time ? '<time>' + time + '</time>' : ''}
    </span>
  </article>`;
}
function approval(p) {
  return `<div class="approval"><div><b>${t('允许运行此命令？', 'Run this command?')}</b>
    <div class="approvalTarget">${e(localName(hostOf(p.id)) + ' · ' + p.path)}</div></div>
    <code>${e(p.pending || 'npm run dev')}</code>
    <div class="inline">${op('deny:' + p.id, t('拒绝', 'Deny'), 'btn') + op('allow:' + p.id, t('允许一次', 'Allow once'), 'btn primary')}</div></div>`;
}
function canSend(p) {
  const peer = p.files.find((f) => f.peer)?.peer;
  if (peer && (!panes[peer] || panes[peer].kind === 'terminal' || !hostOf(peer).online)) return false;
  return !p.pending && (!!p.draft.trim() || p.files.some((f) => !f.peer));
}
function effortMeter(level) {
  const bars = [4, 7, 10, 13].map((height, i) =>
    `<rect x="${1 + i * 4}" y="${14 - height}" width="2" height="${height}" rx="1" opacity="${i <= level ? 1 : 0.24}"/>`);
  return `<svg class="effortMeter" aria-hidden="true" viewBox="0 0 16 16" fill="currentColor">${bars.join('')}</svg>`;
}
function composer(p) {
  const id = p.id, peer = p.files.find((f) => f.peer);
  const files = p.files.map((f, i) => f.peer ? '' :
    op('detach:' + id + ':' + i, icon('paperclip') + text(f.label) + icon('x', 'small'), 'attachment',
      t('移除 ', 'Remove ') + f.label)).join('');
  const [target, context] = peer ? peerInfo(peer.peer, peer.label) : [];
  return `<div class="inputArea"><div class="composer${peer ? ' addressed' : ''}">
    ${peer ? `<div class="recipient">
      ${op('peers:' + id, icon('at-sign') +
        `<span class="recipientText">${text(target)}<small class="trim">${e(context)}</small></span>` +
        icon('chevron-down', 'small'), 'changePeer',
        t('更换收件人', 'Change recipient') + ' · ' + target + ' · ' + context)}
      ${ib('detach:' + id + ':' + p.files.indexOf(peer), 'x', t('移除收件人', 'Remove recipient'))}
    </div>` : ''}
    ${files ? `<div class="attached">${files}</div>` : ''}
    <textarea rows="1" data-draft="${id}" aria-label="${t('消息', 'Message')}" placeholder="${peer ? t('输入要转发的消息', 'Write a message') : t('发消息给 ', 'Message ') + program[p.kind]}">${e(p.draft)}</textarea>
    <div class="composeBar">
      ${ib('attach:' + id, 'plus', t('附件与智能体', 'Attach or mention'))}
      ${peer ? '' : `<div class="composeOptions">
        ${op('model:' + id, text(p.model) + icon('chevron-down', 'small'), 'model', t('模型', 'Model') + ' · ' + p.model)}
        ${op('level:' + id, effortMeter(p.level) + text(levels()[p.level]) + icon('chevron-down', 'small'), 'model', t('推理强度', 'Reasoning effort') + ' · ' + levels()[p.level])}
      </div>`}
      ${p.status === 'running' ? ib('stop:' + id, 'stop', t('停止', 'Stop'), 'end send') : ib('send:' + id, 'arrow-up', t('发送', 'Send'), 'end send', canSend(p) ? '' : 'disabled')}
    </div>
  </div></div>`;
}
function chatBody(p) {
  const log = p.messages.map((m, i) => message(m, i, p)).join('') ||
    `<div class="welcome">${icon(progIcon(p.kind))}<b>${t('与 ', 'Chat with ') + program[p.kind] + t(' 开始对话', '')}</b>
      <span>${e(localName(hostOf(p.id)) + ' · ' + p.path)}</span></div>`;
  return `<div class="stream thread"><div class="conversation">${log}${p.status === 'running' ? `<div class="working">${icon('loader-circle', 'spin')}${t('处理中', 'Working')}</div>` : ''}
    ${p.pending ? approval(p) : ''}</div></div>${composer(p)}`;
}
function shellBody(p) {
  const native = p.mode === 'cli';
  const dir = p.path.split('/').filter(Boolean).pop() || '/';
  const head = `<div class="shellPath"><strong>${e(dir)}</strong> ${icon('git-branch')}main</div>`;
  const log = native
    ? p.messages
        .map((m) => `<div class="command">${m.role === 'user' ? '<b>›</b> ' : ' '}${e(m.body)}</div>`)
        .join('')
    : p.history
        .map(
          (m) =>
            `<div class="command"><div><b>❯</b> ${e(m.cmd)}</div>${m.out ? `<pre>${e(m.out)}</pre>` : ''}</div>`,
        )
        .join('');
  const draft = native ? p.draft : p.command;
  return `<div class="stream tty" data-tty="${p.id}">${head}${log}
    ${native && p.status === 'running' ? op('stop:' + p.id, icon('stop') + t('停止', 'Stop'), 'btn') : ''}
    ${
      p.pending
        ? approval(p)
        : `<label class="prompt"><b>${native ? '›' : '❯'}</b><span class="commandField">
    <span aria-hidden="true" class="echo">${e(draft)}</span><input autocomplete="off" autocapitalize="off" spellcheck="false" data-command="${p.id}" aria-label="${t('命令', 'Command')}" value="${e(draft)}"></span></label>`
    }
  </div>`;
}
function pane(id, first) {
  const p = panes[id],
    h = hostOf(id);
  const empty = `<div class="empty">${icon('cloud-off')}<b>${e(h.name)} ${t('已断开', 'disconnected')}</b>
     ${op('connect:' + h.id, t('重新连接', 'Reconnect'), 'btn primary')}</div>`;
  return `<section class="pane ${p.mode}" data-pane="${id}" data-active="${active === id}">
    ${phone.matches ? '' : paneBar(p, first)}
    ${!h.online ? empty : p.mode === 'gui' ? chatBody(p) : shellBody(p)}
  </section>`;
}
function tracks(n, axis) {
  if (n.id) return 1;
  const a = tracks(n.a, axis), b = tracks(n.b, axis);
  return n.axis === axis ? a + b : Math.max(a, b);
}
function minimum(n, axis) {
  const min = spacePx(axis === 'x' ? '--pane-min-width' : '--pane-min-height');
  const count = tracks(n, axis);
  return min * count + (count - 1) * spacePx('--pane-gap');
}
function splitFraction(n) {
  if (n.manual || n.ratio !== 0.5) return n.ratio;
  const a = tracks(n.a, n.axis);
  return a / (a + tracks(n.b, n.axis));
}
function splitOffset(n) {
  const ratio = splitFraction(n);
  return spacePx('--pane-gap') * (n.manual || n.ratio !== 0.5 ? ratio : 1 - ratio);
}
function layoutTree(n, first = true) {
  if (n.id) return pane(n.id, first);
  const style = `--ratio:${splitFraction(n) * 100}%;--offset:${splitOffset(n)}px;--minA:${minimum(n.a, n.axis)}px;--minB:${minimum(n.b, n.axis)}px;min-width:${minimum(n, 'x')}px;min-height:${minimum(n, 'y')}px`;
  return `<div class="split ${n.axis}" data-branch="${n.uid}" style="${style}">
    ${layoutTree(n.a, first)}${layoutTree(n.b, false)}
    <div role="separator" aria-label="${t('拖动调整大小', 'Resize panes')}" aria-orientation="${n.axis === 'x' ? 'vertical' : 'horizontal'}" tabindex="0" class="handle"></div>
  </div>`;
}
function isOverlayRail() {
  return phone.matches || (drawer && collapsed);
}
function desktop() {
  const tree = active ? (phone.matches || zoom ? leaf(zoom || active) : tabOf(active)) : null;
  const overlayRail = isOverlayRail();
  const hidden = overlayRail ? !drawer : collapsed;
  const modal = overlayRail && !hidden;
  const idle = `<div class="empty">${phone.matches ? '' : foldButton()}${op('space:local', icon('plus') + t('新建工作空间', 'New workspace'), 'btn primary')}</div>`;
  return `<div class="desk ${hidden ? 'noRail' : ''} ${overlayRail ? 'overlayRail' : ''}">${!hidden ? sidebar() : ''}
   ${modal ? '<div class="shade" data-act="toggle"></div>' : ''}
   <main class="stage" ${modal ? 'inert' : ''}>${phone.matches ? phoneBar(panes[active]) : ''}<div class="layout">${tree ? layoutTree(tree) : idle}</div></main></div>`;
}
function shouldFocusInput(id) {
  return pref.autoFocusInput || panes[id]?.mode !== 'gui';
}
function renderSelected(id) {
  render(shouldFocusInput(id) ? id : null);
}
function focusEditor(id) {
  const blocking = $('[data-pane="' + id + '"] :is(.approval button, .empty button)');
  if (blocking) {
    blocking.focus();
    return;
  }
  const field = $('[data-draft="' + id + '"],[data-command="' + id + '"]');
  if (field) {
    const pos = editorPositions.get(panes[id]);
    if (document.activeElement === field) return;
    field.focus({ preventScroll: true });
    if (pos && pos.value === field.value) {
      field.setSelectionRange(pos.start, pos.end, pos.direction);
      field.scrollTop = pos.scrollTop;
      field.scrollLeft = pos.scrollLeft;
    } else field.setSelectionRange(field.value.length, field.value.length);
  }
}
const scrollMemory = {};
function remember() {
  for (const el of $$('.pane .stream,.tree,.settingsBody')) {
    const k = el.closest('[data-pane]')?.dataset.pane || el.dataset.page || 'tree';
    scrollMemory[k] =
      el.scrollHeight - el.clientHeight - el.scrollTop < 4 && el.classList.contains('stream')
        ? 'end'
        : el.scrollTop;
  }
}
function render(focus = '') {
  rememberEditor(document.activeElement);
  const old = overlay.contains(document.activeElement) ? previousTrigger : document.activeElement;
  const where = savedFocus(old);
  const leavingSettings = !!$('.settingsPage') && !settings;
  const enteringSettings = !!settings && !$('.settingsPage');
  const keyFilter = $('#findKey')?.value;
  if (enteringSettings) settingsOrigin = where;
  remember();
  dismiss();
  theme();
  for (const p of Object.values(panes)) delete p.refresh;
  if (drawer && !isOverlayRail()) drawer = false;
  app.innerHTML = settings ? settingsPage() : desktop();
  if (keyFilter && $('#findKey')) {
    $('#findKey').value = keyFilter;
    $('#bindings').innerHTML = bindings(keyFilter);
  }
  for (const el of $$('.pane .stream,.tree,.settingsBody')) {
    const k = el.closest('[data-pane]')?.dataset.pane || el.dataset.page || 'tree';
    const pos = scrollMemory[k] ?? (el.classList.contains('stream') ? 'end' : 0);
    el.scrollTop = pos === 'end' ? el.scrollHeight : pos;
  }
  if (focus) {
    focusEditor(focus);
    $('.session.selected')?.scrollIntoView({ block: 'nearest' });
  } else if (leavingSettings) {
    if (shouldFocusInput(active) && !restoreFocus(settingsOrigin)) focusCurrent();
    settingsOrigin = null;
  } else if (settings) {
    if (!restoreFocus(where)) ($('.settingLink.selected') || $('.settingLink') ||
      $('.settingsInner header button'))?.focus({ preventScroll: true });
  } else if (focus !== null && where && !drawer) restoreFocus(where);
  $('.layout [data-active=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  persist();
}
function focusOnly(id) {
  if (active === id) return;
  markResultRead(id);
  active = id;
  spaceOf(id).last = id;
  panes[id].visited = Date.now();
  $$('.pane').forEach((el) => (el.dataset.active = String(el.dataset.pane === id)));
  if ($('.tree') && !$('[data-node="' + id + '"]')) {
    hiddenSpaces.delete(spaceOf(id).id);
    hiddenHosts.delete(spaceOf(id).host);
    refreshTree();
    $('.session.selected')?.scrollIntoView({ block: 'nearest' });
  }
  $$('.session').forEach((el) => {
    const on = el.dataset.node === id;
    el.classList.toggle('selected', on);
    el.querySelector('button').setAttribute('aria-current', on);
  });
  persist();
}
