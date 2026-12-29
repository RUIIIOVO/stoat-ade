'use strict';
function categories() {
  return {
    general: ['sliders', t('通用', 'General')],
    appearance: ['palette', t('外观', 'Appearance')],
    agents: ['command', t('智能体', 'Agents')],
    terminal: ['terminal', t('终端', 'Terminal')],
    keyboard: ['keyboard', t('快捷键', 'Shortcuts')],
    hosts: ['server', t('远程主机', 'Remote hosts')],
    mobile: ['smartphone', t('手机连接', 'Mobile access')],
  };
}
const group = (title, rows) => `<section class="setGroup"><h2>${e(title)}</h2><div class="setRows">${rows}</div></section>`;
const setting = (label, control, desc = '', glyph = '') => `<div class="setting">
  ${glyph ? icon(glyph) : ''}<div class="settingText"><div>${e(label)}</div>${desc ? `<small>${e(desc)}</small>` : ''}</div>
  <div class="options">${control}</div></div>`;
const selectBox = (
  id,
  choices,
  value,
  label,
) => `<label class="selectBox"><select aria-label="${e(label)}" data-select="${id}">
  ${Object.entries(choices)
    .map(([k, v]) => `<option value="${e(k)}" ${k == value ? 'selected' : ''}>${e(v)}</option>`)
    .join('')}
  </select>${icon('chevron-down', 'small')}</label>`;
const toggle = (id, label) =>
  op(
    'switch:' + id,
    '<span></span>',
    'switch',
    '',
    `role="switch" aria-label="${e(label)}" aria-checked="${pref[id]}"`,
  );
const stepper = (id, label) => `<div class="stepper">
  ${ib('step:' + id + ':-1', 'minus', t('减小', 'Decrease ') + label, '', pref[id] <= 12 ? 'disabled' : '')}
  <output>${pref[id]}</output>${ib('step:' + id + ':1', 'plus', t('增大', 'Increase ') + label, '', pref[id] >= 18 ? 'disabled' : '')}</div>`;
function settingsNav() {
  const sections = [
    [t('偏好设置', 'Preferences'), ['general', 'appearance', 'agents', 'terminal', 'keyboard']],
    [t('连接', 'Connections'), ['hosts', 'mobile']],
  ];
  const links = categories();
  return `<aside class="settingsNav">
    <div class="bar">${op('back', icon('arrow-left') + t('返回', 'Back'), 'return')}</div>
    <nav>${sections.map(([title, keys]) =>
      `<section><h2>${title}</h2>${keys.map((key) => {
        const [glyph, label] = links[key];
        return op(
          'settings:' + key, icon(glyph) + label + (phone.matches ? icon('chevron-right', 'small end') : ''),
          'settingLink ' + (settings === key ? 'selected' : ''), '', `aria-current="${settings === key}"`,
        );
      }).join('')}</section>`).join('')}</nav></aside>`;
}
function preferences() {
  const follow = t('跟随系统', 'System');
  switch (settings) {
    case 'general':
      return (
        group(
          t('界面', 'Interface'),
          setting(
            t('语言', 'Language'),
            selectBox(
              'language',
              { auto: follow, zh: '简体中文', en: 'English' },
              pref.language,
              t('语言', 'Language'),
            ),
          ) +
            setting(
              t('恢复上次工作区', 'Restore workspace on launch'),
              toggle('restore', t('恢复上次工作区', 'Restore workspace')),
            ),
        ) +
        group(
          t('对话', 'Conversations'),
          setting(
            t('发送消息', 'Send message'),
            selectBox(
              'enter',
              { Enter: 'Enter', '⌘Enter': '⌘Enter' },
              pref.enter,
              t('发送消息', 'Send message'),
            ),
          ) +
            setting(
              t('关闭运行中的任务前确认', 'Confirm before closing running tasks'),
              toggle('confirm', t('关闭前确认', 'Confirm close')),
            ) +
            (phone.matches ? '' : setting(
              t('选中会话时自动聚焦输入框', 'Focus input when selecting a conversation'),
              toggle('autoFocusInput', t('选中会话时自动聚焦输入框', 'Focus input when selecting a conversation')),
            )),
        )
      );
    case 'appearance':
      return (
        group(
          t('主题', 'Theme'),
          `<div class="swatches">${['auto', 'light', 'dark']
            .map((id, i) =>
              op(
                'theme:' + id,
                `<span class="sample ${id}"><i></i><i></i><i></i></span><span class="inline">${[follow, t('浅色', 'Light'), t('深色', 'Dark')][i]}${pref.theme === id ? icon('check', 'small') : ''}</span>`,
                'swatch',
                '',
                `aria-pressed="${pref.theme === id}"`,
              ),
            )
            .join('')}</div>`,
        ) +
        group(
          t('文字', 'Text'),
          setting(t('对话字号', 'Conversation size'), stepper('body', t('对话字号', 'text size'))),
        )
      );
    case 'agents':
      return (
        group(
          t('新对话', 'New conversations'),
          setting(
            t('默认视图', 'Default view'),
            selectBox(
              'start',
              { gui: t('图形对话', 'Chat'), cli: t('终端', 'Terminal') },
              pref.start,
              t('默认视图', 'View'),
            ),
          ),
        ) +
        group(
          t('各主机的默认智能体', 'Default agent by host'),
          hosts
            .map((h) =>
              setting(
                localName(h),
                selectBox(
                  'agent:' + h.id,
                  agents,
                  h.agent,
                  localName(h),
                ),
                h.id === 'local' ? '' : h.address,
                progIcon(h.agent),
              ),
            )
            .join(''),
        )
      );
    case 'terminal':
      return (
        group(
          t('字体', 'Font'),
          setting(t('终端字体', 'Typeface'), '<code>JetBrains Mono</code>') +
            setting(t('字号', 'Size'), stepper('terminal', t('终端字号', 'terminal size'))) +
            setting(
              t('行高', 'Line height'),
              selectBox(
                'spacing',
                { 1.25: '1.25', 1.5: '1.5', 1.75: '1.75' },
                pref.spacing,
                t('行高', 'Line height'),
              ),
            ) +
            setting(t('连字', 'Ligatures'), toggle('ligatures', t('连字', 'Ligatures'))),
        ) +
        group(
          t('光标', 'Cursor'),
          setting(
            t('形状', 'Shape'),
            selectBox(
              'cursor',
              { block: t('方块', 'Block'), bar: t('竖线', 'Bar'), underline: t('下划线', 'Underline') },
              pref.cursor,
              t('光标', 'Cursor'),
            ),
          ) +
          `<div class="tty terminalSample">❯ git status --short<br>0O &nbsp;1lI &nbsp;=&gt; &nbsp;!= &nbsp; &lt;= <span class="echo"></span></div>`,
        )
      );
    case 'keyboard':
      return `<div class="inline keyFilter">${icon('search')}<input id="findKey" placeholder="${t('搜索操作或按键', 'Find action or key')}" aria-label="${t('搜索快捷键', 'Find shortcuts')}">
      ${op('resetKeys', t('全部重置', 'Reset all'), 'link end', '',
        Object.keys(systemKeys).every((key) => pref.shortcuts[key] === systemKeys[key]) ? 'disabled' : '')}</div><div id="bindings" class="setRows">${bindings()}</div>`;
    case 'hosts':
      return group(
        t('SSH 主机', 'SSH hosts'),
        hosts
          .filter((h) => h.id !== 'local')
          .map((h) =>
            setting(
              h.name,
              `<span class="hostStatus">${h.online ? t('已连接', 'Connected') : t('已断开', 'Disconnected')}</span>` +
              op(
                (h.online ? 'disconnect:' : 'connect:') + h.id,
                h.online ? t('断开', 'Disconnect') : t('连接', 'Connect'),
                'btn',
              ) + ib('hostMenu:' + h.id, 'more-horizontal', t('管理主机', 'Host actions')),
              h.address + (h.port && +h.port !== 22 ? ':' + h.port : ''),
              h.online ? 'monitor' : 'cloud-off',
            ),
          )
          .join('') + op('addHost', icon('plus') + t('添加主机', 'Add host'), 'link addHost'),
      );
    case 'mobile':
      return (
        group(
          t('远程访问', 'Remote access'),
          setting(t('Stoat 官方隧道', 'Stoat tunnel'), toggle('tunnel', t('官方隧道', 'Tunnel'))) +
            setting(
              t('配对新设备', 'Pair device'),
              op('pair', icon('scan-qr') + t('显示配对码', 'Show code'), 'btn'),
            ),
        ) +
        group(
          t('已授权的设备', 'Authorized devices'),
          devices.length
            ? devices
                .map((name, i) =>
                  setting(name, op('revoke:' + i, t('撤销授权', 'Revoke'), 'btn'), '', 'smartphone'),
                )
                .join('')
            : `<p class="muted">${t('暂无设备', 'No devices')}</p>`,
        )
      );
  }
  return '';
}
function bindings(query = '') {
  return (
    Object.entries(keyName())
      .filter(([id, label]) =>
        (label + shortcutText(id)).toLowerCase().includes(query.trim().toLowerCase()),
      )
      .map(([id, label]) =>
        setting(
          label,
          op(
            'record:' + id,
            record === id
              ? t('请按快捷键', 'Press keys')
              : e(shortcutText(id)) || t('设置按键', 'Assign key'),
            'keys ' + (record === id ? 'capturing' : ''),
            '', `aria-label="${e(label + ' · ' + (record === id ? t('请按快捷键', 'Press keys') : shortcutText(id) || t('设置按键', 'Assign key')))}"`,
          ) +
            ib(
              'resetKey:' + id,
              'rotate-ccw',
              t('重置', 'Reset'),
              '',
              pref.shortcuts[id] === systemKeys[id] ? 'disabled' : '',
            ),
        ),
      )
      .join('') || `<p class="muted">${t('没有匹配的快捷键', 'No shortcuts found')}</p>`
  );
}
function settingsPage() {
  const mobileList = phone.matches && settings === 'list';
  if (settings === 'list' && !phone.matches) settings = 'general';
  const name = mobileList ? t('设置', 'Settings') : categories()[settings][1];
  return `<div class="settingsPage">${phone.matches ? '' : settingsNav()}
    <main class="settingsBody" data-page="${settings}">
      <div class="settingsInner">
        <header>${phone.matches ? ib(mobileList ? 'back' : 'settings:list', 'arrow-left', t('返回', 'Back')) : ''}<h1>${name}</h1>
        ${mobileList ? '' : ib('back', 'x', t('关闭设置', 'Close settings'), 'end')}</header>
        ${mobileList ? settingsNav() : preferences()}
      </div>
    </main>
  </div>`;
}
function changeKey(id, key) {
  record = '';
  const found = key && Object.keys(pref.shortcuts).find((k) => k !== id && pref.shortcuts[k] === key);
  if (found) {
    render();
    confirmAction(
      t('替换快捷键？', 'Replace shortcut?'),
      t(
        '“' + key + '”已分配给“' + keyName()[found] + '”。',
        key + ' is assigned to ' + keyName()[found] + '.',
      ),
      t('替换', 'Replace'),
      () => {
        pref.shortcuts[found] = '';
        pref.shortcuts[id] = key;
        render();
      },
    );
  } else {
    pref.shortcuts[id] = key;
    render();
  }
}
function hostDialog(id) {
  const h = host(id);
  dialog(
    h ? t('编辑主机', 'Edit host') : t('添加主机', 'Add host'),
    `
    <label>${t('名称', 'Name')}<input name="name" class="field" maxlength="40" value="${e(h?.name)}" placeholder="Mac mini" required></label>
    <label>${t('SSH 地址', 'SSH address')}<input name="address" autocomplete="off" class="field" placeholder="user@host" value="${e(h?.address)}" required></label>
    <label>${t('端口', 'Port')}<input type="number" name="port" class="field" min="1" max="65535" value="${h?.port || 22}" required></label>`,
    h ? t('保存', 'Save') : t('添加', 'Add'),
    (data) => {
      if (
        !data.name.trim() ||
        !data.address.trim() ||
        /\s/.test(data.address) ||
        data.address.includes('://')
      )
        return t('请检查名称和 SSH 地址。', 'Check the name and SSH address.');
      if (hosts.some((other) => other !== h && other.name === data.name.trim()))
        return t('请使用不同的主机名。', 'Choose another name.');
      const item = h || { id: newId(), online: true, agent: 'codex' };
      Object.assign(item, { name: data.name.trim(), address: data.address.trim(), port: data.port });
      if (!h) hosts.push(item);
      render();
      if (!h) spaceDialog(item.id);
    },
  );
}
function spaceDialog(id, kind) {
  const h = host(id);
  if (!h?.online) return;
  dialog(
    t('新建工作空间', 'New workspace'),
    `
    <label>${t('主机', 'Host')}<select name="host" class="field">${hosts
      .filter((h) => h.online)
      .map((v) => `<option value="${v.id}" ${id === v.id ? 'selected' : ''}>${e(localName(v))}</option>`)
      .join('')}</select></label>
    <label>${t('目录', 'Directory')}<input name="path" class="field" value="${active && spaceOf(active).host === id ? e(panes[active].path) : '~'}" required></label>
    <label>${t('打开方式', 'Open with')}<select class="field" name="kind">${Object.keys(program)
      .map((k) => `<option value="${k}" ${k === (kind || h.agent) ? 'selected' : ''}>${displayName(k)}</option>`)
      .join('')}</select></label>`,
    t('打开', 'Open'),
    (data) => {
      const path = data.path.trim().replace(/\/+$/, '') || '/';
      const existing = spaces.find((s) => s.host === data.host && s.path === path);
      beginNew(existing || makeSpace(newId(), data.host, path), data.kind);
    },
  );
  $('[name="host"]').onchange = (ev) => {
    $('[name="path"]').value = '~';
    $('[name="kind"]').value = kind || host(ev.target.value).agent;
  };
}
function accessDialog() {
  pref.tunnel = true;
  render();
  dialog(
    t('手机配对', 'Pair phone'),
    `<div class="pair">${icon('pair')}<p>${t('演示码，不会连接设备。', 'Preview code. No device will connect.')}</p></div>`,
    t('模拟配对', 'Simulate pairing'),
    () => {
      devices.push('iPhone · ' + newId());
      render();
    },
  );
}
function settingAction(action, id, value, el) {
  switch (action) {
    case 'settings':
      settings = id === 'home' ? (phone.matches ? 'list' : 'general') : id;
      record = '';
      drawer = false;
      render();
      break;
    case 'back':
      settings = '';
      record = '';
      render();
      break;
    case 'switch':
      pref[id] = !pref[id];
      render();
      break;
    case 'theme':
      pref.theme = id;
      render();
      break;
    case 'step':
      pref[id] = Math.max(12, Math.min(18, pref[id] + Number(value)));
      render();
      break;
    case 'record':
      record = record === id ? '' : id;
      $('#bindings').innerHTML = bindings($('#findKey').value);
      $('[data-act="record:' + id + '"]')?.focus({ preventScroll: true });
      break;
    case 'resetKey':
      changeKey(id, systemKeys[id]);
      break;
    case 'resetKeys':
      confirmAction(t('重置全部快捷键？', 'Reset all shortcuts?'), '', t('重置', 'Reset'), () => {
        record = '';
        pref.shortcuts = { ...systemKeys };
        render();
      });
      break;
    case 'pair':
      accessDialog();
      break;
    case 'revoke':
      confirmAction(t('撤销设备授权？', 'Revoke device access?'), devices[id], t('撤销', 'Revoke'), () => {
        devices.splice(Number(id), 1);
        render();
      });
      break;
    case 'addHost':
      hostDialog();
      break;
    case 'editHost':
      hostDialog(id);
      break;
    case 'hostMenu':
      menu(
        el,
        option('space:' + id, 'folder-plus', t('打开目录', 'Open directory'), '', !host(id).online) +
          option('editHost:' + id, 'pencil', t('编辑', 'Edit')) +
          option('removeHost:' + id, 'trash', t('移除主机', 'Remove host')),
      );
      break;
    case 'removeHost':
      confirmAction(
        t('移除主机？', 'Remove host?'),
        t('同时移除这台主机的目录和会话。', 'This removes the host’s folders and sessions.'),
        t('移除', 'Remove'),
        () => {
          for (const s of spaces.filter((s) => s.host === id))
            for (const pid of s.tabs.flatMap(leaves)) removePane(pid);
          spaces = spaces.filter((s) => s.host !== id);
          hosts = hosts.filter((h) => h.id !== id);
          hiddenHosts.delete(id);
          if (hosts.length === 1) hiddenHosts.delete('local');
          render();
        },
      );
      break;
    case 'disconnect':
      host(id).online = false;
      hiddenHosts.add(id);
      render();
      break;
    case 'connect':
      host(id).online = true;
      hiddenHosts.delete(id);
      render();
      notice(t('已重连 ', 'Reconnected to ') + host(id).name);
      break;
  }
}
