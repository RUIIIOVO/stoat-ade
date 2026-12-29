'use strict';
function folderLabel(s) {
  return spaces.some((item) => item !== s && item.host === s.host && item.name === s.name)
    ? s.path : s.name;
}

function peerInfo(id, fallback) {
  const p = panes[id];
  if (!p) return [fallback, t('已关闭', 'Closed')];
  const h = hostOf(id), s = spaceOf(id);
  const same = s.tabs.flatMap(leaves).filter((key) => panes[key].title === p.title);
  const suffix = same.length > 1 ? ' #' + (same.indexOf(id) + 1) : '';
  const offline = !h.online || p.kind === 'terminal';
  return [p.title + suffix, [localName(h), folderLabel(s), displayName(p.kind)].join(' · ') +
    (offline ? t('（不可用）', ' (unavailable)') : '')];
}
const peerLabel = (id, fallback) => peerInfo(id, fallback).join(' · ');

// 先按原文查找，再转义各段，避免把检索词作为正则表达式或 HTML 执行。
function markedLabel(label, terms) {
  if (!terms[0]) return e(label);
  const lower = label.toLowerCase();
  let html = '', offset = 0;
  while (offset < label.length) {
    let start = -1, length = 0;
    for (const term of terms) {
      const i = lower.indexOf(term, offset);
      if (i >= 0 && (start < 0 || i < start)) {
        start = i;
        length = term.length;
      }
    }
    if (start < 0) break;
    html += e(label.slice(offset, start)) + '<mark>' + e(label.slice(start, start + length)) + '</mark>';
    offset = start + length;
  }
  return html + e(label.slice(offset));
}

function fitPicker() {
  const panel = $('.pickerLayer'), viewport = window.visualViewport;
  if (!panel || !viewport) return;
  panel.style.setProperty('--visible-height', viewport.height + 'px');
  panel.style.setProperty('--keyboard-top', viewport.offsetTop + 'px');
}
window.visualViewport?.addEventListener('resize', fitPicker);
window.visualViewport?.addEventListener('scroll', fitPicker);

// 选择器共享键盘、鼠标、分页和焦点逻辑。分组标题不占方向键的停靠位置。
function pickerList(panel, { renderGroup, renderItem, choose, actions, onHighlight }) {
  const input = panel.querySelector('input');
  const list = panel.querySelector('[role=listbox]');
  let items = [], cursor = -1, loaded = 0, lastGroup;
  function appendRows() {
    const end = Math.min(items.length, loaded + 40);
    while (loaded < end) {
      const item = items[loaded];
      if (!loaded || item.group !== items[loaded - 1].group) {
        list.insertAdjacentHTML('beforeend', renderGroup(item));
        lastGroup = list.lastElementChild.querySelector('.groupItems');
      }
      lastGroup.insertAdjacentHTML('beforeend', renderItem(item, loaded++));
    }
  }
  function highlight(index, scroll = true) {
    if (!items.length) return;
    index = Math.max(0, Math.min(items.length - 1, index));
    while (index >= loaded || (loaded < items.length && loaded - index < 16)) appendRows();
    if (cursor >= 0) $('#match-' + cursor)?.setAttribute('aria-selected', 'false');
    cursor = index;
    const row = $('#match-' + index);
    row.setAttribute('aria-selected', 'true');
    input.setAttribute('aria-activedescendant', row.id);
    onHighlight?.(items[cursor]);
    if (scroll) row.scrollIntoView({ block: 'nearest' });
  }
  function replaceItems(next, empty) {
    items = next;
    loaded = 0;
    cursor = -1;
    list.replaceChildren();
    input.removeAttribute('aria-activedescendant');
    if (items.length) {
      appendRows();
      highlight(0, false);
    } else empty(list);
    list.scrollTop = 0;
  }
  list.onscroll = () => {
    if (loaded < items.length && list.scrollTop + list.clientHeight >= list.scrollHeight - 160) appendRows();
  };
  list.onpointermove = (ev) => {
    const row = ev.target.closest('[role=option]');
    if (!row || ev.pointerType !== 'mouse' || !(ev.movementX || ev.movementY)) return;
    const n = Number(row.id.slice(6));
    if (cursor !== n) highlight(n, false);
  };
  list.onclick = (ev) => {
    const row = ev.target.closest('[role=option]');
    if (!row) return;
    ev.stopPropagation();
    const item = items[Number(row.id.slice(6))];
    const mark = ev.target.closest('.markAction');
    if (actions && mark) actions(item, mark);
    else choose(item);
  };
  if (actions) list.oncontextmenu = (ev) => {
    const row = ev.target.closest('[role=option]');
    if (!row || items[Number(row.id.slice(6))].run) return;
    ev.preventDefault();
    ev.stopPropagation();
    actions(items[Number(row.id.slice(6))], row, { x: ev.clientX, y: ev.clientY });
  };
  panel.onkeydown = (ev) => {
    if (actions && cursor >= 0 && !items[cursor].run && !ev.isComposing &&
        (ev.key === 'ContextMenu' || (ev.key === 'F10' && ev.shiftKey))) {
      ev.preventDefault();
      const row = $('#match-' + cursor);
      actions(items[cursor], row.querySelector('.markAction') || row);
      return;
    }
    if (ev.isComposing || ev.keyCode === 229 || ev.target.matches('select') ||
        ev.metaKey || ev.ctrlKey || ev.altKey || ev.shiftKey || !items.length) return;
    const key = ev.key;
    let next = cursor;
    if (key === 'Enter' && (ev.target === input || ev.target === panel)) {
      ev.preventDefault();
      if (!ev.repeat) choose(items[cursor]);
      return;
    }
    if (key === 'ArrowDown' || key === 'ArrowUp') next += key === 'ArrowDown' ? 1 : -1;
    else if (!input.value && (key === 'ArrowRight' || key === 'ArrowLeft')) {
      const step = key === 'ArrowRight' ? 1 : -1;
      while (items[next + step]?.group === items[cursor].group) next += step;
      if (!items[next + step]) next = cursor;
      else {
        next += step;
        while (next > 0 && items[next - 1].group === items[next].group) next--;
      }
    } else if (!input.value && ['Home', 'End'].includes(key)) next = key === 'Home' ? 0 : items.length - 1;
    else return;
    ev.preventDefault();
    input.focus({ preventScroll: true });
    highlight(next);
  };
  return {
    replaceItems, current: () => items[cursor],
    select(id) { highlight(items.findIndex(item => item.id === id)); },
  };
}

function pickerRow(index, body, description, current = false, tip = '') {
  return `<button type="button" class="match${current ? ' current' : ''}" id="match-${index}"
    role="option" tabindex="-1" aria-selected="false" aria-current="${current}"
    aria-label="${e(description)}" ${tip ? 'title="' + e(tip) + '"' : ''}>${body}</button>`;
}

function sessionPicker(trigger, source = null, startWithCreate = false) {
  const choosing = !!source;
  const selected = choosing ? source.files.find((f) => f.peer)?.peer : active;
  const title = choosing ? t('发送给智能体', 'Send to agent') : keyName().search;
  const hint = choosing ? t('选择收件人', 'Choose a recipient')
    : t('搜索目录、会话或操作', 'Search folders, sessions or actions');
  const placeholder = !choosing && phone.matches ? title : hint;
  const targetSpace = focusedSpace();
  let createFirst = startWithCreate;
  let operations = choosing ? [] : searchActions(trigger, targetSpace);
  const entries = [];
  for (const s of spaces) {
    const h = host(s.host);
    if (choosing && !h.online) continue;
    const ids = s.tabs.flatMap(leaves), folder = folderLabel(s);
    const counts = new Map(), seen = new Map();
    for (const id of ids) counts.set(panes[id].title, (counts.get(panes[id].title) || 0) + 1);
    for (const id of ids) {
      const p = panes[id], name = p.title;
      seen.set(name, (seen.get(name) || 0) + 1);
      if (choosing && (source.id === id || p.kind === 'terminal')) continue;
      const agent = displayName(p.kind);
      const label = counts.get(name) > 1 ? name + ' #' + seen.get(name) : name;
      const meta = [folder, localName(h), agent].join(' · ');
      const last = p.messages.at(-1)?.body || p.history.at(-1)?.cmd || '';
      const recent = choosing ? p.receivedAt : p.visited;
      const rank = s.id === (source || panes[active])?.space ? 1 : 2;
      entries.push({
        id, p, h, label, meta, folder, recent, rank, last, group: s.id,
        index: [label, meta, s.path, s.name, h.address, p.kind].join(' ').toLowerCase(),
      });
    }
  }
  entries.sort((a, b) => (b.recent || 0) - (a.recent || 0));
  for (const entry of entries.slice(0, 4)) if (entry.recent) entry.rank = 0;
  entries.sort((a, b) => a.rank - b.rank);
  const available = hosts.filter((h) => entries.some((v) => v.h === h));
  const filters = available.length > 1 ? `<label class="selectBox hostFilter">
    <select id="filterHost" aria-label="${t('按主机筛选', 'Filter by host')}">
      <option value="">${t('全部主机', 'All hosts')}</option>
      ${available.map((h) => `<option value="${h.id}">${e(localName(h))}</option>`).join('')}
    </select>${icon('chevron-down', 'small')}</label>` : '';
  dismiss();
  previousTrigger = trigger;
  app.inert = true;
  overlay.innerHTML = `<div class="layer modal pickerLayer">
    <section class="dialog picker sessionPicker${startWithCreate ? ' quickCreate' : ''}" role="dialog" aria-modal="true" aria-label="${title}">
      <header class="pickerHeader">
        <label class="pickerSearch">${icon(choosing ? 'at-sign' : 'search')}
          <input id="findSession" type="search" autocomplete="off" spellcheck="false" role="combobox"
            aria-controls="matches" aria-expanded="true" aria-autocomplete="list"
            aria-label="${hint}" placeholder="${placeholder}">
        </label>
        ${filters}
        ${ib('dismiss', 'x', t('关闭', 'Close'), 'pickerClose')}
      </header>
      <div class="matches" id="matches" role="listbox" aria-label="${title}"></div>
      <footer class="pickerFoot">
        <span class="pickerCount" role="status"></span>
        <span class="pickerKeys" aria-hidden="true">
          <span class="groupKeys"><kbd>←</kbd><kbd>→</kbd>${t('分组', 'Group')}</span>
          <span><kbd>↑</kbd><kbd>↓</kbd>${t('选择', 'Select')}</span>
          <span><kbd>↵</kbd><span class="enterHint"></span></span>
        </span>
      </footer>
    </section></div>`;
  const input = $('#findSession'), filter = $('#filterHost');
  const count = $('.pickerCount');
  const currentLabel = choosing ? t('已选收件人', 'Selected recipient') : t('当前会话', 'Current session');
  let terms;
  const panel = $('.picker');
  function execute(item) {
    dismiss();
    if (trigger?.isConnected) trigger.focus({ preventScroll: true });
    item.run();
  }
  const results = pickerList(panel, {
    onHighlight(item) {
      panel.querySelector('.enterHint').textContent = item.run ? t('执行', 'Run')
        : choosing ? t('选择', 'Choose') : t('打开', 'Open');
    },
    renderGroup({ folder, h, group, heading, location }) {
      if (heading) {
        return `<section class="actionGroup" role="group" aria-label="${e(heading)}">
          <div class="directoryName">${icon('command')}${e(heading)}${location ? text(location) : ''}</div>
          <div class="groupItems"></div></section>`;
      }
      const showHost = !filter?.value && available.length > 1;
      const hostText = showHost ? `<small class="trim">${markedLabel(localName(h), terms)}</small>` : '';
      return `<section class="directoryGroup" role="group" aria-label="${e(folder + ' · ' + localName(h))}">
        <div class="directoryName" title="${e(localName(h) + ' · ' + ws(group).path)}">
          ${icon('folder-open')}<span class="trim">${markedLabel(folder, terms)}</span>${hostText}
        </div>
        <div class="groupItems"></div>
      </section>`;
    },
    renderItem(item, index) {
      const { id, p, h, label, meta, last } = item;
      if (item.run) {
        const key = createFirst && item.digit ? item.digit : item.keys;
        const body = icon(item.glyph) + `<span class="trim">${markedLabel(label, terms)}</span>` +
          (key ? `<kbd>${e(key)}</kbd>` : '');
        return pickerRow(index, body, label);
      }
      const { label: statusLabel, mark } = sessionStatus(p);
      const current = selected === id;
      const description = [meta, label, current && currentLabel, statusLabel].filter(Boolean);
      const agent = displayName(p.kind);
      const showAgent = terms.some((term) => term && agent.toLowerCase().includes(term));
      const state = mark
        ? `<span class="matchMark markAction" title="${e(statusLabel + ' · ' + t('会话操作', 'Session actions'))}">${mark}${icon('more-horizontal')}</span>`
        : h.online ? '' : `<span class="matchMark">${icon('cloud-off')}</span>`;
      const body = `${icon(progIcon(p.kind))}
        <span class="matchTitle">
          <span class="trim">${markedLabel(label, terms)}</span>
          ${showAgent ? `<small class="trim">${markedLabel(agent, terms)}</small>` : ''}
          ${state}
          ${current ? icon('check', 'small') : ''}
        </span>`;
      return pickerRow(index, body, description.join(' · '), current,
        [...description, last].filter(Boolean).join('\n'));
    },
    actions({ id }, anchor, point = null) {
      const rect = anchor.getBoundingClientRect();
      const refreshed = hasResult(panes[id]) && !panes[id].resultRead;
      const scroll = $('#matches').scrollTop;
      markResultRead(id);
      panel.inert = true;
      showMenu(rect, sessionOptions(id), '', point);
      overlay.onBack = () => {
        $('.popover').parentElement.remove();
        panel.inert = false;
        if (refreshed) {
          update();
          results.select(id);
          $('#matches').scrollTop = scroll;
        }
        input.focus({ preventScroll: true });
      };
    },
    choose(item) {
      if (item.run) return execute(item);
      const { id } = item;
      if (choosing) {
        source.files = source.files.filter((f) => !f.peer);
        source.files.push({ peer: id, label: peerLabel(id) });
        render(source.id);
      } else openSession(id);
    },
  });
  // 数字新建仍使用同一个搜索框。普通搜索允许以数字开头的目录、会话名。
  if (!choosing) {
    panel.jumpToCreate = () => {
      if (createFirst) return;
      const current = results.current();
      const previous = { text: input.value, host: filter?.value, scroll: $('#matches').scrollTop };
      overlay.onBack = () => {
        operations = searchActions(trigger, targetSpace);
        input.value = previous.text;
        if (filter) filter.value = previous.host;
        search();
        if (current?.id) results.select(current.id);
        $('#matches').scrollTop = previous.scroll;
        input.focus();
      };
      if (current?.group && !current.run) {
        operations = searchActions(trigger, ws(current.group));
      }
      input.value = '';
      if (filter) filter.value = '';
      createFirst = true;
      update();
      input.focus();
    };
    input.onkeydown = (ev) => {
      if (!createFirst || input.value || ev.isComposing || ev.keyCode === 229 ||
          ev.metaKey || ev.ctrlKey || ev.altKey || ev.shiftKey) return;
      const item = operations.find(op => op.digit === ev.key);
      if (item) {
        ev.preventDefault();
        if (!ev.repeat) execute(item);
      }
    };
  }
  function update() {
    terms = input.value.trim().toLowerCase().split(/\s+/);
    const query = terms.join(' ');
    const matchesAll = item => terms.every(term => item.index.includes(term));
    const matches = entries.filter(item => (!filter?.value || item.h.id === filter.value) && matchesAll(item));
    // 空白搜索展示会话。没有会话或按数字新建时展示可用操作。
    const includeActions = !filter?.value && (query || createFirst || !entries.length);
    const actions = includeActions ? operations.filter(matchesAll) : [];
    const score = item => {
      const name = item.label.toLowerCase();
      return name === query ? 0 : name.startsWith(query) ? 1 : name.includes(query) ? 2 : 3;
    };
    if (query) {
      matches.sort((a, b) => score(a) - score(b));
      actions.sort((a, b) => score(a) - score(b));
    }
    const actionsFirst = createFirst || (query && actions.length &&
      (!matches.length || score(actions[0]) < score(matches[0])));
    // 保持目录内的会话相邻。命中操作时，输入框、过滤和回车选择逻辑完全相同。
    const groups = new Map();
    for (const item of actionsFirst ? [...actions, ...matches] : [...matches, ...actions]) {
      if (!groups.has(item.group)) groups.set(item.group, []);
      groups.get(item.group).push(item);
    }
    const total = matches.length + actions.length;
    panel.querySelector('.pickerKeys').hidden = !total;
    panel.querySelector('.groupKeys').hidden = !!input.value || groups.size < 2;
    const counts = [];
    if (matches.length) counts.push(matches.length + (choosing
      ? t(' 个收件人', matches.length === 1 ? ' recipient' : ' recipients')
      : t(' 个会话', matches.length === 1 ? ' session' : ' sessions')));
    if (actions.length) counts.push(actions.length + t(' 个操作', actions.length === 1 ? ' action' : ' actions'));
    count.textContent = createFirst ? t('按数字直接新建', 'Press a number to create')
      : counts.join(' · ') || t('0 个结果', '0 results');
    filter?.parentElement.classList.toggle('filtered', !!filter.value);
    results.replaceItems([...groups.values()].flat(), (list) => {
      const message = !choosing ? t('没有匹配的结果', 'No matching results')
        : entries.length ? t('没有匹配的会话', 'No matching sessions')
        : t('没有其他在线的智能体', 'No other agents online');
      list.innerHTML = `<div class="noMatches">${icon('search')}${message}</div>`;
      if (entries.length || operations.length) {
        const reset = document.createElement('button');
        reset.className = 'link';
        reset.textContent = t('清除搜索和筛选', 'Clear search and filters');
        reset.onclick = () => {
          input.value = '';
          if (filter) filter.value = '';
          update();
          input.focus();
        };
        list.querySelector('.noMatches').append(reset);
      }
    });
  }
  function search() {
    if (createFirst) overlay.onBack = null;
    createFirst = false;
    update();
  }
  input.oninput = (ev) => { if (!ev.isComposing) search(); };
  input.oncompositionend = search;
  if (filter) filter.onchange = () => {
    search();
    if (!phone.matches) input.focus();
  };
  update();
  fitPicker();
  if (!phone.matches) input.focus({ preventScroll: true });
  else {
    panel.tabIndex = -1;
    panel.focus({ preventScroll: true });
  }
}
