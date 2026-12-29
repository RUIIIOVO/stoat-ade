'use strict';
let tipTimer, noticeTimer, fileTarget, previousTrigger, drag;
const tooltip = $('#tip');
function spacePx(name) {
  return parseFloat(getComputedStyle(root).getPropertyValue(name));
}
function hideTip() {
  clearTimeout(tipTimer);
  tooltip.hidden = true;
}
function notice(message) {
  const target = $('#notice');
  target.textContent = message;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => {
    target.textContent = '';
  }, 2400);
}
function dismiss(restore = false) {
  hideTip();
  const back = overlay.onBack;
  overlay.onBack = null;
  if (restore && back) {
    back();
    return;
  }
  overlay.replaceChildren();
  app.inert = false;
  $('.preview')?.remove();
  if (previousTrigger?.dataset.popupOpen) {
    previousTrigger.removeAttribute('aria-expanded');
    delete previousTrigger.dataset.popupOpen;
  }
  if (restore) previousTrigger?.focus({ preventScroll: true });
  previousTrigger = null;
  if (restore && Object.values(panes).some((p) => p.refresh)) render();
}
function option(action, name, label, tail = '', disabled = false) {
  return op(
    action,
    (name ? icon(name) : '') +
      text(label) +
      (tail === true ? `<span class="tail">${icon('check', 'small')}</span>`
        : tail ? `<span class="tail keyHint">${e(tail)}</span>` : ''),
    'opt',
    '',
    disabled ? 'disabled' : '',
  );
}
function menu(el, items, cls = '', point = null) {
  dismiss();
  previousTrigger = el;
  if (!el.hasAttribute('aria-expanded')) {
    el.setAttribute('aria-expanded', 'true');
    el.dataset.popupOpen = 'true';
  }
  showMenu(el.getBoundingClientRect(), items, cls, point);
}
function showMenu(rect, items, cls = '', point = null) {
  overlay.insertAdjacentHTML('beforeend', `<div class="layer"><div class="popover ${cls}" tabindex="-1">${items}</div></div>`);
  const panel = $('.popover');
  if (!phone.matches) {
    const w = panel.offsetWidth,
      h = panel.offsetHeight;
    const gap = spacePx(panel.matches('.choiceMenu') ? '--menu-gap' : '--overlay-gap'), edge = spacePx('--edge-gap');
    const near = (position, extent, limit) =>
      position + extent + gap <= limit - edge ? position + gap : position - gap - extent;
    const x = point
      ? near(point.x, w, innerWidth)
      : (panel.matches('.choiceMenu') ? rect.left + w > innerWidth :
          cls === 'newTabMenu' || rect.right > innerWidth - w || rect.left > innerWidth / 2)
        ? rect.right - w
        : rect.left;
    const below = innerHeight - edge - rect.bottom - gap;
    const above = rect.top - edge - gap;
    const flip = below < h && above > below;
    const available = point ? innerHeight - 2 * edge : Math.max(above, below);
    const height = Math.min(available, h);
    if (h > height) panel.style.maxHeight = height + 'px';
    const y = point ? near(point.y, height, innerHeight) : flip ? rect.top - height - gap : rect.bottom + gap;
    panel.style.left = Math.min(innerWidth - w - edge, Math.max(edge, x)) + 'px';
    panel.style.top = Math.min(innerHeight - height - edge, Math.max(edge, y)) + 'px';
  }
  panel.focus({ preventScroll: true });
}
function dialog(title, html, submit, callback, initial = '') {
  const origin = previousTrigger || document.activeElement;
  dismiss();
  previousTrigger = origin;
  app.inert = true;
  overlay.innerHTML = `<div class="layer modal"><form class="dialog" role="dialog" aria-modal="true" aria-labelledby="dialogTitle">
    <div class="inline"><h2 id="dialogTitle">${e(title)}</h2>${ib('dismiss', 'x', t('关闭', 'Close'))}</div>
    ${html}<p class="muted error" role="alert" hidden></p>
    ${submit ? `<div class="actions">${op('dismiss', t('取消', 'Cancel'), 'btn')}<button class="btn primary" type="submit">${e(submit)}</button></div>` : ''}
  </form></div>`;
  const form = $('.dialog');
  form.onsubmit = (ev) => {
    ev.preventDefault();
    const error = callback(Object.fromEntries(new FormData(form)));
    if (typeof error === 'string' && error) {
      const label = form.querySelector('.error');
      label.hidden = false;
      label.textContent = error;
    } else if (form.isConnected) dismiss();
  };
  const target =
    form.querySelector(initial || 'input:not([type=hidden])') ||
    form.querySelector('[type=submit]') ||
    form.querySelector('button');
  target?.focus();
  if (target?.type === 'text') target.select();
}
function confirmAction(title, body, cta, run) {
  dialog(title, body ? `<p>${e(body)}</p>` : '', cta, () => {
    dismiss();
    run();
  });
}
function rename(id, folder = false) {
  const obj = folder ? ws(id) : panes[id],
    prop = folder ? 'name' : 'title';
  dialog(
    t('重命名', 'Rename'),
    `<input aria-label="${t('名称', 'Name')}" name="title" class="field" value="${e(obj[prop])}" maxlength="60" required>`,
    t('保存', 'Save'),
    (d) => {
      if (!d.title.trim()) return t('请输入名称。', 'Enter a name.');
      obj[prop] = d.title.trim();
      if (!folder) obj.renamed = true;
      render();
    },
  );
}
function closePane(id) {
  const p = panes[id],
    last = active;
  const run = () => {
    removePane(id);
    if (last !== id && panes[last]) spaceOf(last).last = last;
    renderSelected(active);
  };
  const unfinished = p.status === 'running' || p.status === 'waiting';
  if ((unfinished && pref.confirm) || p.draft || p.command || p.files.length) {
    confirmAction(
      t('关闭窗格？', 'Close pane?'),
      unfinished
        ? t('任务还没结束。关闭后将停止任务。', 'This will stop the task.')
        : t('尚未发送的内容会丢失。', 'Unsent content will be lost.'),
      t('关闭窗格', 'Close pane'),
      run,
    );
  } else run();
}
function newMenu(el, s) {
  if (!host(s.host).online) return;
  const choices = createKinds.map((kind) => option(
    'tab:' + s.id + ':' + kind, progIcon(kind), displayName(kind),
    kind === host(s.host).agent ? pref.shortcuts.new : '',
  ));
  menu(el, choices.join(''), 'newTabMenu');
  const panel = $('.newTabMenu');
  panel.setAttribute('aria-label', t('新建标签页', 'New tab') + ' · ' + s.name);
  panel.dataset.spaceId = s.id;
}
function splitMenu(el, id) {
  const rows = Object.keys(program)
    .map(
      (k) => `<div class="splitChoice">
    <span class="label">${icon(progIcon(k))}${displayName(k)}</span><span class="end">
    ${['x', 'y']
      .map((axis) =>
        ib(
          'split:' + id + ':' + axis + ':' + k,
          axis === 'x' ? 'columns-2' : 'rows',
          shortcut(
            panes[id].kind === k ? (axis === 'x' ? 'right' : 'down') : '',
            displayName(k) + ' · ' + keyName()[axis === 'x' ? 'right' : 'down'],
          ),
        ),
      )
      .join('')}</span></div>`,
    )
    .join('');
  menu(
    el,
    `<div class="splitHead">${t('分屏', 'Split')}<div class="end"><span>${t('向右', 'Right')}</span><span>${t('向下', 'Down')}</span></div></div>` +
      rows,
    'splitPicker',
  );
}
function sessionOptions(id) {
  const pane = panes[id];
  const items = [option('rename:' + id, 'pencil', t('重命名', 'Rename'))];
  if (!hostOf(id).online) {
    items.push(option('connect:' + spaceOf(id).host, 'wifi', t('重新连接', 'Reconnect')));
    return items.join('');
  }
  if (pane.kind !== 'terminal') {
    const chat = pane.mode === 'gui';
    items.push(option('view:' + id, chat ? 'terminal' : 'message-square',
      chat ? t('切换为终端', 'Show terminal') : t('切换为对话', 'Show chat'), pref.shortcuts.view));
  }
  items.push(option('split:' + id + ':x:' + pane.kind, 'columns-2', t('向右分屏', 'Split right'), pref.shortcuts.right));
  items.push(option('split:' + id + ':y:' + pane.kind, 'rows', t('向下分屏', 'Split down'), pref.shortcuts.down));
  if (!phone.matches && leaves(tabOf(id)).length > 1) {
    const full = zoom === id;
    items.push(option('zoom:' + id, full ? 'shrink' : 'expand',
      full ? t('还原窗格', 'Restore pane') : t('放大窗格', 'Zoom pane'), pref.shortcuts.zoom));
  }
  items.push(option('close:' + id, 'x', t('关闭窗格', 'Close pane'), pref.shortcuts.close));
  return items.join('');
}
function paneMenu(el, id, point = null) {
  menu(el, sessionOptions(id), '', point);
}
function preview(el) {
  $('.preview')?.remove();
  if (phone.matches || !el) return;
  const [act, id, axis] = el.dataset.act.split(':');
  if (act !== 'split') return;
  const layout = $('.layout'), gap = spacePx('--pane-gap');
  const node = replace(tabOf(id), id, { axis, ratio: 0.5, a: leaf(id), b: leaf('preview') });
  const box = { left: 0, top: 0, width: Math.max(layout.clientWidth, minimum(node, 'x')),
    height: Math.max(layout.clientHeight, minimum(node, 'y')) };
  let n = node;
  while (!n.id) {
    const size = n.axis === 'x' ? 'width' : 'height';
    const start = n.axis === 'x' ? 'left' : 'top';
    const cut = Math.max(minimum(n.a, n.axis), Math.min(box[size] - gap - minimum(n.b, n.axis),
      box[size] * splitFraction(n) - splitOffset(n)));
    if (leaves(n.a).includes('preview')) {
      box[size] = cut;
      n = n.a;
    } else {
      box[start] += cut + gap;
      box[size] -= cut + gap;
      n = n.b;
    }
  }
  const mark = document.createElement('div');
  mark.className = 'preview';
  for (const [key, value] of Object.entries(box)) mark.style[key] = value + 'px';
  layout.append(mark);
}
function diff(p, i, j) {
  const f = p.messages[i].files[j];
  const changes = Number(j)
    ? '  #[test]\n+ fn focus_after_split() {\n+     let mut view = workspace();\n+     let pane = view.split(Right);\n+     assert_eq!(view.focused(), pane);\n+ }'
    : '  let pane = self.insert(axis);\n- self.focus(self.previous);\n+ self.focus(pane.id);\n  self.save_layout();';
  dialog(f, `<pre class="diff">${e(changes)}</pre>`);
}
function redraw(p) {
  persist();
  if (!settings && currentIDs().includes(p.id)) {
    const el = $('[data-pane="' + p.id + '"] .stream');
    if (el) el.scrollTop = el.scrollHeight;
    render(p.id);
  } else if (!settings && $('.tree')) refreshTree();
}
const streams = new WeakMap();
function simulate(p, answer, outcome = 'done') {
  p.status = 'running';
  delete p.pending;
  p.sample = false;
  const index = p.messages.length;
  const reply = { role: 'reply', timestamp: Date.now(), body: '' };
  p.messages.push(reply);
  streams.set(p, reply);
  redraw(p);
  const tick = setInterval(() => {
    if (p.status !== 'running' || !panes[p.id] || streams.get(p) !== reply) {
      clearInterval(tick);
      return;
    }
    reply.body = answer.slice(0, reply.body.length + 2);
    const target = $('[data-pane="' + p.id + '"] .stream');
    if (target) {
      const near = target.scrollTop + target.clientHeight >= target.scrollHeight - 32;
      const el = target.querySelectorAll('article .prose')[index];
      if (el) el.textContent = reply.body;
      if (near) target.scrollTop = target.scrollHeight;
    }
    if (reply.body.length === answer.length) {
      clearInterval(tick);
      p.status = outcome;
      p.resultRead = false;
      streams.delete(p);
      persist();
      if (!settings && !overlay.firstChild && !drag) {
        const pane = $('[data-pane="' + p.id + '"]');
        if (pane && p.mode === 'gui') {
          pane.querySelector('.working')?.remove();
          pane
            .querySelector('.send')
            ?.replaceWith(
              buttonFromHTML(
                ib(
                  'send:' + p.id,
                  'arrow-up',
                  t('发送', 'Send'),
                  'end send',
                  canSend(p) ? '' : 'disabled',
                ),
              ),
            );
        } else if (pane && p.mode === 'cli') render();
        if ($('.tree')) refreshTree();
      } else p.refresh = true;
    }
  }, 85);
}
function buttonFromHTML(html) {
  const tmp = document.createElement('template');
  tmp.innerHTML = html;
  return tmp.content.firstElementChild;
}
function send(p) {
  if (!hostOf(p.id).online || p.status === 'running' || !canSend(p)) return;
  const body = p.draft.trim(),
    peer = p.files.find((f) => f.peer);
  if (peer) peer.label = peerLabel(peer.peer);
  const files = p.files.filter((f) => !f.peer).map((f) => f.label);
  if (!p.messages.length && !p.renamed && body) p.title = Array.from(body).slice(0, 26).join('');
  p.messages.push({ role: 'user', timestamp: Date.now(), body, attached: p.files.map((f) => f.label).join(' · ') });
  p.draft = '';
  p.files = [];
  if (peer) {
    const other = panes[peer.peer];
    other.receivedAt = Date.now();
    other.messages.push({ role: 'user', timestamp: Date.now(), body, attached: [peerLabel(p.id), ...files].join(' · ') });
    if (other.status !== 'running' && !other.pending) other.status = 'waiting';
    simulate(p, t('已发送到 ', 'Sent to ') + peer.label);
    return;
  }
  if (/^(模拟报错|simulate error)$/i.test(body)) {
    simulate(p, t('模拟请求超时，请重试。', 'Simulated request timed out. Please retry.'), 'error');
    return;
  }
  if (/^(模拟等待输入|simulate input)$/i.test(body)) {
    simulate(p, t('要处理哪个目录？', 'Which directory should I use?'), 'waiting');
    return;
  }
  if (/npm run|启动|执行命令|审批|run dev/i.test(body)) {
    p.pending = 'npm run dev';
    p.status = 'waiting';
    redraw(p);
    return;
  }
  simulate(
    p,
    /分屏|split/i.test(body)
      ? t(
          '按 ⌘D 向右分屏，按 ⇧⌘D 向下分屏。新窗格会沿用当前目录。',
          'Use ⌘D to split right or ⇧⌘D to split down.',
        )
      : t('这是一条模拟回复。当前目录是 ', 'This is a simulated reply. The current folder is ') +
          p.path +
          '。',
  );
}
function runCommand(p) {
  p.at = undefined;
  if (p.mode === 'cli') {
    if (p.draft.trim() === 'exit' && p.fromShell) {
      p.status = 'idle';
      streams.delete(p);
      p.mode = 'shell';
      p.kind = 'terminal';
      p.title = 'zsh';
      p.draft = '';
      p.fromShell = false;
      render(p.id);
      return;
    }
    send(p);
    return;
  }
  const cmd = p.command.trim();
  p.command = '';
  if (!cmd) return;
  const host = hostOf(p.id);
  const commands = {
    pwd: p.path,
    hostname: host.address.split('@').pop(),
    ls: 'assets    docs    README.md',
    'git status': 'On branch main\nChanges not staged for commit:\n  modified: src/pane.rs',
    'git status --short': ' M src/pane.rs\n M tests/focus.rs',
    help: ['pwd', 'ls', 'cd', 'git status', ...Object.keys(agents), 'clear', 'exit'].join('   '),
  };
  let out =
    commands[cmd] ?? t('设计预览 · 输入 help 查看示例命令', 'Design preview · type help for examples');
  if (cmd === 'clear') {
    p.history = [];
    render(p.id);
    return;
  }
  if (cmd === 'exit') {
    closePane(p.id);
    return;
  }
  if (Object.hasOwn(agents, cmd)) {
    p.kind = cmd;
    p.mode = 'cli';
    p.fromShell = true;
    p.model = models[cmd][0];
    p.title = program[cmd];
    p.history.push({ cmd, out: '' });
    render(p.id);
    return;
  }
  if (cmd.startsWith('cd ')) {
    const v = cmd.slice(3).trim();
    p.path = /^(~|\/)/.test(v)
      ? v
      : v === '..'
        ? p.path.split('/').slice(0, -1).join('/') || '/'
        : p.path + '/' + v;
    out = '';
  }
  if (cmd.startsWith('echo ')) out = cmd.slice(5);
  p.history.push({ cmd, out });
  render(p.id);
  const el = $('[data-pane="' + p.id + '"] .tty');
  if (el) el.scrollTop = el.scrollHeight;
}

function toggleRail() {
  const oldRail = $('.desk > .sidebar:not([inert])');
  const start = oldRail?.getBoundingClientRect();
  const stageLeft = $('.stage')?.getBoundingClientRect().left;
  if (isOverlayRail()) drawer = !drawer;
  else collapsed = !collapsed;
  render();
  const button = $('.sidebar [data-act="toggle"]') || $('.unfold');
  button?.focus({ preventScroll: true });
  if (drawer) $('.session.selected')?.scrollIntoView({ block: 'nearest' });
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;

  const motion = { duration: 220, easing: 'cubic-bezier(.4,0,.2,1)' };
  const stage = $('.stage');
  if (stage && stageLeft != null) {
    const delta = stageLeft - stage.getBoundingClientRect().left;
    if (delta) stage.animate([{ marginLeft: delta + 'px' }, { marginLeft: '0px' }], motion);
  }
  const rail = $('.sidebar');
  const hidden = { opacity: 0, transform: 'translateX(-100%)' };
  const visible = { opacity: 1, transform: 'translateX(0)' };
  if (rail) {
    rail.animate([hidden, visible], motion);
  } else if (oldRail) {
    oldRail.inert = true;
    Object.assign(oldRail.style, {
      position: 'fixed', top: start.top + 'px', left: start.left + 'px',
      width: start.width + 'px', height: start.height + 'px', zIndex: 7,
      background: 'var(--panel)', pointerEvents: 'none'
    });
    $('.desk').append(oldRail);
    oldRail.animate([visible, hidden], motion).onfinish = () => oldRail.remove();
  }
}

function act(el) {
  const [action, id, value, extra] = el.dataset.act.split(':'),
    p = panes[id],
    s = ws(id);
  const anchor = overlay.contains(el) ? previousTrigger || el : el;
  if (action === 'dismiss') {
    dismiss(true);
    return;
  }
  if (overlay.firstChild) {
    dismiss();
    if (anchor?.isConnected) anchor.focus({ preventScroll: true });
  }
  switch (action) {
    case 'toggle':
      toggleRail();
      break;
    case 'quickChat':
      dispatch('new');
      break;
    case 'go':
      openSession(id);
      break;
    case 'moreSessions': {
      if (expandedLists.has(id)) expandedLists.delete(id);
      else expandedLists.add(id);
      const list = el.closest('.sessions');
      const before = new Set(Array.from(list.querySelectorAll('[data-node]'), (row) => row.dataset.node));
      list.innerHTML = projectSessions(s);
      persist();
      const item = expandedLists.has(id)
        ? Array.from(list.querySelectorAll('[data-node]')).find((row) => !before.has(row.dataset.node))?.querySelector('.treeLabel')
        : list.querySelector('.moreSessions');
      item?.focus({ preventScroll: true });
      item?.scrollIntoView({ block: 'nearest' });
      break;
    }
    case 'fold':
      if (hiddenSpaces.has(id)) hiddenSpaces.delete(id);
      else hiddenSpaces.add(id);
      render();
      $('[data-act="fold:' + id + '"]')?.focus({ preventScroll: true });
      break;
    case 'hostFold':
      if (hiddenHosts.has(id)) hiddenHosts.delete(id);
      else hiddenHosts.add(id);
      render();
      $('[data-act="hostFold:' + id + '"]')?.focus({ preventScroll: true });
      break;
    case 'space':
      spaceDialog(id);
      break;
    case 'newMenu':
      newMenu($('[data-act="newMenu:' + id + '"]') || anchor, s);
      break;
    case 'tab':
      beginNew(s, value);
      break;
    case 'rename':
      rename(id);
      break;
    case 'renameDir':
      rename(id, true);
      break;
    case 'sessionMenu':
      markResultRead(id);
      menu($('[data-act="sessionMenu:' + id + '"]') || anchor, sessionOptions(id));
      break;
    case 'paneMenu':
      paneMenu(anchor, id);
      break;
    case 'search':
      sessionPicker(anchor);
      break;
    case 'pickPane':
      menu(
        anchor,
        currentIDs()
          .map((i) => option('go:' + i, panes[i].kind, panes[i].title, active === i))
          .join(''),
      );
      break;
    case 'zoom':
      activate(id, true);
      zoom = zoom === id ? '' : id;
      renderSelected(id);
      break;
    case 'close':
      closePane(id);
      break;
    case 'splitMenu':
      splitMenu(anchor, id);
      break;
    case 'split':
      splitPane(id, value, extra);
      break;
    case 'view':
      markResultRead(id);
      p.mode = p.mode === 'gui' ? 'cli' : 'gui';
      activate(id, id === zoom);
      renderSelected(id);
      break;
    case 'diff':
      diff(p, value, extra);
      break;
    case 'copy':
      navigator.clipboard
        .writeText(p.messages[value].body)
        .then(() => {
          el.classList.add('copied');
          el.innerHTML = icon('check');
          clearTimeout(el.copyTimer);
          el.copyTimer = setTimeout(() => {
            el.classList.remove('copied');
            el.innerHTML = icon('copy');
          }, 1200);
        })
        .catch(() => notice(t('请选择文字复制', 'Select text to copy')));
      break;
    case 'model':
      menu(
        el,
        `<div class="choiceTitle">${t('模型', 'Model')}</div>` +
          models[p.kind].map((m, i) => option('setModel:' + id + ':' + i, null, m, p.model === m)).join(''),
        'choiceMenu',
      );
      break;
    case 'setModel':
      p.model = models[p.kind][Number(value)];
      render(id);
      break;
    case 'level':
      menu(
        el,
        `<div class="choiceTitle">${t('推理强度', 'Reasoning')}</div>` +
          levels().map((m, i) => op('setLevel:' + id + ':' + i,
            effortMeter(i) + text(m) + (i === p.level ? `<span class="tail">${icon('check', 'small')}</span>` : ''), 'opt')).join(''),
        'choiceMenu effortMenu',
      );
      break;
    case 'setLevel':
      p.level = Number(value);
      render(id);
      break;
    case 'attach':
      menu(
        el,
        option('file:' + id, 'paperclip', t('添加文件', 'Attach files')) +
          option('peers:' + id, 'at-sign', t('发送给智能体', 'Send to agent')),
      );
      break;
    case 'file':
      attachFile(id);
      break;
    case 'peers':
      sessionPicker(anchor, p);
      break;
    case 'detach':
      p.files.splice(Number(value), 1);
      render(id);
      break;
    case 'send':
      send(p);
      break;
    case 'stop':
      p.status = 'idle';
      streams.delete(p);
      p.sample = false;
      p.messages.push({ role: 'reply', timestamp: Date.now(), body: t('已停止', 'Stopped') });
      redraw(p);
      break;
    case 'allow':
    case 'deny':
      simulate(
        p,
        action === 'allow'
          ? t('模拟执行完成。', 'Simulated command complete.')
          : t('已取消这次操作。', 'Operation cancelled.'),
        action === 'allow' ? 'done' : 'idle',
      );
      break;
    default:
      settingAction(action, id, value, anchor);
  }
}
function attachFile(id) {
  if (drawer) toggleRail();
  fileTarget = id;
  $('#files').click();
}
function splitPane(id, axis, kind) {
  if (!hostOf(id).online) return;
  insertSplit(id, axis, kind);
  renderSelected(active);
  $('[data-active=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}
function dispatch(action) {
  if (action === 'settings') {
    settings = settings ? '' : phone.matches ? 'list' : 'general';
    drawer = false;
    render();
    return;
  }
  if (settings) return;
  if (action === 'focusSwitch') return switchFocus();
  if (Object.hasOwn(focusDirections, action)) return focusDirection(focusDirections[action]);
  if (action === 'prevAgent' || action === 'nextAgent') return cycleAgent(action === 'prevAgent' ? -1 : 1);
  if (action === 'focusTree') return focusTree();
  if (action === 'focusEditor') return focusCurrent();
  if (action === 'nextPane') return movePane();
  if (Object.hasOwn(program, action)) return createIn(focusedSpace(), action);
  if (action === 'search') {
    sessionPicker(document.activeElement);
    return;
  }
  const id = active,
    s = spaceOf(active),
    p = panes[id];
  if (action === 'toggle') {
    const editing = document.activeElement?.matches('[data-draft],[data-command]');
    toggleRail();
    if (!drawer && (editing || collapsed)) focusCurrent();
    return;
  }
  if (action === 'space') {
    const target = focusedSpace();
    spaceDialog(target && host(target.host).online ? target.host : 'local');
    return;
  }
  if (action === 'new') return createIn(focusedSpace());
  if (!id) {
    spaceDialog('local');
    return;
  }
  if (!hostOf(id).online && !['next', 'prev', 'close', 'zoom'].includes(action)) return;
  if (action === 'zoom' && currentIDs().length > 1 && !phone.matches) {
    zoom = zoom ? '' : id;
    renderSelected(id);
  }
  if (action === 'close') closePane(id);
  if (action === 'next' || action === 'prev') {
    const delta = action === 'next' ? 1 : -1;
    const n = s.tabs[(s.tabs.indexOf(tabOf(id)) + delta + s.tabs.length) % s.tabs.length];
    openSession(leaves(n)[0]);
  }
  if (action === 'view' && p.kind !== 'terminal') {
    p.mode = p.mode === 'gui' ? 'cli' : 'gui';
    renderSelected(id);
  }
  if (action === 'right' || action === 'down') splitPane(id, action === 'right' ? 'x' : 'y');
}
function combo(ev) {
  if (['Shift', 'Alt', 'Meta', 'Control', 'CapsLock', 'Fn'].includes(ev.key)) return '';
  const key = ev.code.startsWith('Key')
    ? ev.code.slice(3)
    : { ...arrowLabels, BracketLeft: '[', BracketRight: ']', Comma: ',', Period: '.', Space: 'Space', Slash: '/', Backquote: '\x60' }[ev.code] || ev.key;
  return (
    (ev.ctrlKey ? '⌃' : '') +
    (ev.altKey ? '⌥' : '') +
    (ev.shiftKey ? '⇧' : '') +
    (ev.metaKey ? '⌘' : '') +
    key
  );
}
document.addEventListener(
  'keydown',
  (ev) => {
    if (ev.isComposing || ev.keyCode === 229) return;
    const key = combo(ev);
    if (ev.key === 'Escape') {
      ev.preventDefault();
      if (ev.repeat) return;
      if (overlay.firstChild) {
        dismiss(true);
        return;
      }
      if (record) {
        record = '';
        render();
        return;
      }
      if (settings) {
        settings = phone.matches && settings !== 'list' ? 'list' : '';
        render();
        return;
      }
      if (drawer) {
        focusCurrent();
        return;
      }
      if (ev.target.closest('.sidebar,.handle,.paneBar,.phoneBar')) {
        focusCurrent();
        return;
      }
      if (zoom) {
        zoom = '';
        renderSelected(active);
        return;
      }
      if (panes[active]?.status === 'running') {
        $('[data-act="stop:' + active + '"]')?.click();
        return;
      }
      return;
    }
    if (overlay.firstChild) {
      const pop = $('.popover');
      const picker = $('.sessionPicker');
      if (!pop && picker?.jumpToCreate && key && key === createPrefix()) {
        ev.preventDefault();
        if (!ev.repeat) picker.jumpToCreate();
        return;
      }
      if (pop?.classList.contains('newTabMenu') && key && key === pref.shortcuts.new) {
        ev.preventDefault();
        if (!ev.repeat) beginNew(ws(pop.dataset.spaceId));
        return;
      }
      if (pop) {
        menuKeys(ev, pop);
      } else if (ev.key === 'Tab' && $('.modal')) {
        const items = $$('.dialog :is(button,input,select):not(:disabled,[tabindex="-1"])');
        if (ev.shiftKey && (document.activeElement === items[0] || document.activeElement === $('.picker'))) {
          ev.preventDefault();
          items.at(-1).focus();
        } else if (!ev.shiftKey && document.activeElement === items.at(-1)) {
          ev.preventDefault();
          items[0].focus();
        }
      }
      return;
    }
    if (drawer && ev.key === 'Tab') {
      const items = $$('.sidebar button:not(:disabled)').filter((b) => getComputedStyle(b).visibility !== 'hidden');
      const from = ev.shiftKey ? items[0] : items.at(-1);
      if (document.activeElement === from || !$('.sidebar')?.contains(document.activeElement)) {
        ev.preventDefault();
        (ev.shiftKey ? items.at(-1) : items[0])?.focus();
      }
      return;
    }
    if (record) {
      ev.preventDefault();
      if (!key) return;
      if (ev.key === 'Backspace' || ev.key === 'Delete') {
        changeKey(record, '');
        return;
      }
      if (!ev.metaKey && !ev.ctrlKey && !ev.altKey && !/^F[0-9]+$/.test(key)) {
        notice(t('请同时按下修饰键', 'Include a modifier key'));
        return;
      }
      changeKey(record, key);
      return;
    }
    const action = Object.keys(pref.shortcuts).find((k) => key && pref.shortcuts[k] === key);
    if (settingsKeys(ev, action)) {
      ev.preventDefault();
      return;
    }
    if (ev.target.id === 'findKey' && ['Enter', 'ArrowDown'].includes(ev.key)) {
      ev.preventDefault();
      $('#bindings .keys')?.focus();
      return;
    }
    if (ev.target.matches('.keys') && ['ArrowUp', 'ArrowDown'].includes(ev.key)) {
      ev.preventDefault();
      const keys = $$('#bindings .keys');
      const next = keys.indexOf(ev.target) + (ev.key === 'ArrowUp' ? -1 : 1);
      (next < 0 ? $('#findKey') : keys[next])?.focus();
      return;
    }
    if (ev.repeat && ev.key === 'Enter' && ev.target.matches('button')) {
      ev.preventDefault();
      return;
    }
    if (treeKeys(ev)) return;
    const plainJ = key === 'J' && !ev.target.closest('input,textarea,select,[contenteditable]');
    if (!settings && (plainJ || (key && key === createPrefix()))) {
      ev.preventDefault();
      if (!ev.repeat) sessionPicker(document.activeElement, null, true);
      return;
    }
    if (action && (!settings || action === 'settings')) {
      ev.preventDefault();
      if (!ev.repeat || Object.hasOwn(focusDirections, action)) dispatch(action);
      return;
    }
    if (
      ev.key === 'Enter' &&
      ev.target.dataset.draft &&
      ((pref.enter === 'Enter' && !ev.shiftKey) || ev.metaKey || ev.ctrlKey)
    ) {
      ev.preventDefault();
      send(panes[ev.target.dataset.draft]);
      return;
    }
    if (ev.target.dataset.command) {
      const p = panes[ev.target.dataset.command];
      if (ev.key === 'Enter') {
        ev.preventDefault();
        runCommand(p);
        return;
      }
      if (p.mode === 'shell' && ['ArrowUp', 'ArrowDown'].includes(ev.key)) {
        ev.preventDefault();
        const len = p.history.length;
        p.at = Math.min(len, Math.max(0, (p.at ?? len) + (ev.key === 'ArrowUp' ? -1 : 1)));
        ev.target.value = p.history[p.at]?.cmd || '';
        ev.target.dispatchEvent(new Event('input', { bubbles: true }));
      }
    }
    if (ev.target.matches('.handle') && ev.key === 'Enter') {
      ev.preventDefault();
      updateRatio(ev.target.parentElement, null);
      persist();
      return;
    }
    if (ev.target.matches('.handle') && ev.key.startsWith('Arrow')) {
      ev.preventDefault();
      const split = ev.target.parentElement;
      const cut = split.classList.contains('x') ? ev.target.offsetLeft : ev.target.offsetTop;
      updateRatio(split, cut + (['ArrowUp', 'ArrowLeft'].includes(ev.key) ? -16 : 16));
      persist();
    }
  },
  true,
);
document.addEventListener('click', (ev) => {
  const button = ev.target.closest('[data-act]');
  if (button) {
    hideTip();
    act(button);
    return;
  }
  if (ev.target.matches('.layer')) {
    if (!phone.matches && $('.choiceMenu')) {
      const next = $$('.composeOptions .model').find((control) => {
        const r = control.getBoundingClientRect();
        return r.left <= ev.clientX && ev.clientX < r.right && r.top <= ev.clientY && ev.clientY < r.bottom;
      });
      if (next && next !== previousTrigger) return act(next);
    }
    dismiss(true);
    return;
  }
  const term = ev.target.closest('[data-tty]');
  if (term && !getSelection().toString()) focusEditor(term.dataset.tty);
});
document.addEventListener('contextmenu', (ev) => {
  const pane = ev.target.closest('[data-pane]');
  const row = ev.target.closest('[data-node]');
  const folder = ev.target.closest('[data-space]');
  if (!folder && !pane) return;
  if (pane && ev.target.closest('.thread') && getSelection().toString()) return;
  if (pane && (ev.altKey || ev.target.closest('input,textarea,[contenteditable]'))) return;
  ev.preventDefault();
  const point = { x: ev.clientX, y: ev.clientY };
  if (pane) {
    const id = pane.dataset.pane;
    focusOnly(id);
    paneMenu(pane.querySelector('[data-act^="paneMenu:"]') || pane, id, point);
  } else if (row) {
    paneMenu(row.querySelector('.rowAction'), row.dataset.node, point);
  } else {
    folderMenu(folder.querySelector('.treeLabel'), folder.dataset.space, point);
  }
});
document.addEventListener('input', (ev) => {
  const el = ev.target;
  if (el.id === 'findKey') {
    $('#bindings').innerHTML = bindings(el.value);
    return;
  }
  const id = el.dataset.draft || el.dataset.command,
    p = panes[id];
  if (!p) return;
  if (p.mode === 'shell') p.command = el.value;
  else p.draft = el.value;
  if (el.dataset.command) el.previousElementSibling.textContent = el.value;
  const send = $('[data-act="send:' + id + '"]');
  if (send) send.disabled = !canSend(p);
});
document.addEventListener('change', (ev) => {
  const el = ev.target;
  if (el.id === 'files') {
    const p = panes[fileTarget];
    if (p) for (const f of el.files) p.files.push({ label: f.name });
    el.value = '';
    render(fileTarget);
    return;
  }
  if (!el.dataset.select) return;
  const [key, id] = el.dataset.select.split(':');
  if (key === 'agent') host(id).agent = el.value;
  else pref[key] = el.value;
  render();
});
function hover(ev) {
  const button = ev.target.closest('[data-act]');
  if (button?.dataset.act.startsWith('split:')) preview(button);
  const target = ev.target.closest('[data-tip]');
  if (!target || phone.matches || ev.pointerType === 'touch') return;
  if (target.matches('.composeOptions .model')) {
    const label = target.querySelector('.trim');
    if (target.matches('[aria-expanded=true]') ||
        (label.scrollWidth <= label.clientWidth && !target.querySelector('.effortMeter'))) return;
  }
  if (target.matches('.session .treeLabel')) {
    const title = target.querySelector('.trim');
    if (title.scrollWidth <= title.clientWidth && target.dataset.tip === title.textContent) return;
  }
  hideTip();
  tipTimer = setTimeout(() => {
    if (!target.isConnected) return;
    const rect = target.getBoundingClientRect();
    const gap = spacePx('--overlay-gap');
    tooltip.textContent = target.dataset.tip;
    tooltip.hidden = false;
    tooltip.style.left =
      Math.max(
        gap,
        Math.min(
          innerWidth - tooltip.offsetWidth - gap,
          rect.left + rect.width / 2 - tooltip.offsetWidth / 2,
        ),
      ) + 'px';
    tooltip.style.top =
      (rect.bottom + tooltip.offsetHeight + spacePx('--edge-gap') > innerHeight
        ? rect.top - tooltip.offsetHeight - gap
        : rect.bottom + gap) + 'px';
  }, 450);
}
document.addEventListener('pointerover', hover);
document.addEventListener('pointerout', (ev) => {
  hideTip();
  if (ev.target.closest('[data-act^="split:"]')) preview(null);
});
document.addEventListener('focusin', (ev) => {
  const panel = ev.target.closest('[data-pane]');
  if (panel) focusOnly(panel.dataset.pane);
  if (ev.target.closest('.splitPicker')) preview(ev.target.closest('[data-act]'));
});
function updateRatio(el, cut) {
  const node = branchById(tabOf(active), el.dataset.branch);
  if (!node) return;
  const length = (node.axis === 'x' ? el.clientWidth : el.clientHeight) - spacePx('--pane-gap');
  const min = minimum(node.a, node.axis), max = length - minimum(node.b, node.axis);
  if (cut !== null && min >= max) return;
  node.manual = cut !== null;
  node.ratio = node.manual ? Math.min(max, Math.max(min, cut)) / length : 0.5;
  el.style.setProperty('--ratio', splitFraction(node) * 100 + '%');
  el.style.setProperty('--offset', splitOffset(node) + 'px');
}
window.addEventListener('focus', () => {
  if (!phone.matches && !settings && !drawer && !overlay.firstChild && active && shouldFocusInput(active)) {
    focusEditor(active);
  }
});
let focusOnClick;
document.addEventListener('click', (ev) => {
  const id = focusOnClick;
  focusOnClick = null;
  if (id && id === active && ev.detail === 1 && !ev.shiftKey && !overlay.firstChild &&
      !getSelection().toString() && !ev.target.closest('button,input,textarea,summary,a')) {
    focusEditor(id);
  }
});
document.addEventListener('pointerdown', (ev) => {
  const panel = ev.target.closest('[data-pane]');
  focusOnClick = ev.button === 0 && panel && panel.dataset.pane !== active &&
    shouldFocusInput(panel.dataset.pane) ? panel.dataset.pane : null;
  if (panel) {
    if (panel.dataset.pane === active) markResultRead(active);
    else focusOnly(panel.dataset.pane);
  }
  if (ev.button === 0 && ev.target.matches('.composer, .composeBar, .composeOptions')) {
    ev.preventDefault();
    ev.target.closest('.composer').querySelector('textarea').focus({ preventScroll: true });
  }
  const handle = ev.target.closest('.handle');
  if (!handle) return;
  handle.setPointerCapture(ev.pointerId);
  handle.classList.add('drag');
  drag = handle.parentElement;
  ev.preventDefault();
});
document.addEventListener('pointermove', (ev) => {
  if (!drag) return;
  const rect = drag.getBoundingClientRect();
  const distance = drag.classList.contains('x') ? ev.clientX - rect.left : ev.clientY - rect.top;
  updateRatio(drag, distance - spacePx('--pane-gap') / 2);
});
function endDrag() {
  if (drag) {
    $('.drag')?.classList.remove('drag');
    drag = null;
    persist();
  }
}
document.addEventListener('pointerup', endDrag);
document.addEventListener('pointercancel', endDrag);
document.addEventListener('dblclick', (ev) => {
  if (ev.target.matches('.handle')) {
    updateRatio(ev.target.parentElement, null);
    persist();
  }
});
window.addEventListener('resize', () => {
  hideTip();
  if ($('.popover')) dismiss();
  $('.layout [data-active=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
});
phone.onchange = () => {
  drawer = false;
  zoom = '';
  render();
};
dark.onchange = theme;
window.addEventListener('pagehide', persist);
function scene() {
  const args = new URLSearchParams(location.hash.slice(1)),
    id = args.get('scene');
  if (!id) {
    render();
    if (!phone.matches && active && shouldFocusInput(active)) focusEditor(active);
    return;
  }
  if (args.get('theme')) pref.theme = args.get('theme');
  if (id === 'search') {
    // 在设计稿中呈现最近访问、同名终端和不同主机的状态。
    ['g', 'z', 'r', 'a'].forEach((key, index) => { panes[key].visited = index + 1; });
    panes.a.resultRead = true;
  }
  if (id === 'many' || id === 'long-list') manySessions();
  if (id === 'long-list' && isOverlayRail()) drawer = true;
  if (id === 'recipient') {
    panes.a.files.push({ peer: 'r', label: peerLabel('r') });
    panes.a.draft = '帮我确认一下最新的构建结果。';
  }
  if (id === 'sidebar' || id === 'new-tab') activate('g');
  if (id === 'local-only') {
    hosts = [host('local')];
    spaces = spaces.filter((s) => s.host === 'local');
    panes = Object.fromEntries(spaces.flatMap((s) => s.tabs.flatMap(leaves)).map((key) => [key, panes[key]]));
    drawer = isOverlayRail();
  }
  if (id === 'statuses') {
    const s = ws('stoat');
    const p = makePane(s, 'pi', '同步项目依赖');
    p.status = 'error';
    p.messages = [
      { role: 'user', timestamp: Date.now(), body: '同步一下项目依赖。' },
      { role: 'reply', timestamp: Date.now(), body: '请求超时，未能同步依赖。请检查网络后重试。' },
    ];
    s.tabs.push(leaf(p.id));
    activate(p.id);
    drawer = isOverlayRail();
  }
  if (id === 'pi') {
    const s = ws('stoat');
    const p = makePane(s, 'pi', '整理命令行参数');
    p.status = 'done';
    p.messages = [
      { role: 'user', timestamp: Date.now(), body: '列出启动参数，按用途分组。' },
      { role: 'reply', timestamp: Date.now(), body: '已按工作目录、模型选择和会话恢复分组。每组都附了一个使用示例。' },
    ];
    s.tabs.push(leaf(p.id));
    activate(p.id);
  }
  if (id === 'remote') activate('r');
  if (id === 'approval') activate('f');
  if (id === 'offline') activate('log');
  if (['drawer', 'new-tab', 'sidebar'].includes(id) && isOverlayRail()) drawer = true;
  if (id === 'pane-focus') {
    removePane('z');
    insertSplit('a', 'x', 'codex');
    activate('a');
  }
  if (id === 'mixed') insertSplit('a', 'x', 'terminal');
  if (id === 'shell') activate('z');
  if (id === 'cli') panes.a.mode = 'cli';
  if (id === 'single') zoom = 'a';
  if (id === 'grid') insertSplit('z', 'y', 'codex');
  if (id === 'empty') {
    const sid = appendTab(ws('stoat'), 'codex');
    activate(sid);
  }
  if (id === 'confirm') activate('r');
  if (id === 'settings') settings = phone.matches ? 'list' : 'general';
  if (categories()[id]) settings = id;
  if (id === 'pair') settings = 'mobile';
  if (id === 'add-host') settings = 'hosts';
  render();
  if (id === 'pane-focus') focusEditor(active);
  if (id === 'pair') accessDialog();
  if (id === 'add-host') hostDialog();
  if (id === 'new-space') spaceDialog('local');
  if (id === 'confirm') closePane('r');
  if (id === 'new-tab') {
    const trigger = $('[data-act="newMenu:web"]');
    trigger.scrollIntoView({ block: 'nearest' });
    newMenu(trigger, ws('web'));
  }
  if (id === 'session') paneMenu($('[data-act="paneMenu:a"]'), 'a');
  if (id === 'model') act($('[data-act="model:a"]'));
  if (id === 'conflict') {
    settings = 'keyboard';
    render();
    changeKey('space', '⌘D');
  }
  if (id === 'focus') {
    focusTree();
    $('[data-act="go:z"]')?.focus();
  }
  if (id === 'search' || id === 'commands') sessionPicker($('.railSearch') || $('.unfold'));
  if (['peers', 'many'].includes(id)) sessionPicker($('[data-act="attach:a"]'), panes.a);
  if (id === 'split') {
    splitMenu($('[data-act="splitMenu:a"]') || $('.phoneBar .end'), 'a');
    preview($('[data-act="split:a:x:terminal"]'));
  }
}
scene();
