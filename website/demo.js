// A local, deterministic scene. It never invokes an agent or starts a shell.
function createWorkspace() {
  const desktop = document.querySelector('.desktop')
  const railRow = (mark, label, className = '') =>
    `<div class="rail-row ${className}">${icon(mark, mark)}<span>${label}</span></div>`
  const title = (agent, label) => `
    <div class="pane-bar">
      ${icon(agent, agent)}<span>${label}</span>
      <button class="view-icon" aria-label="${label}的终端视图" aria-pressed="false"
        title="切换对话和终端">${icon('terminal')}${icon('message-square')}</button>
      ${icon('columns-2')}${icon('rows')}${icon('expand', 'expand')}${icon('x')}
    </div>`
  const composer = (mark, permission, model) => `
    <div class="composer" aria-hidden="true">
      <div class="tag">${icon('codex', 'codex')}方向键翻页 ${icon('x')}</div>
      <div class="line"><span class="placeholder">发消息给 ${mark === 'codex' ? 'Codex' : 'Claude Code'}</span><span class="draft"></span></div>
      <div class="toolbar">
        ${icon('plus')}
        <span>${icon('shield-check')}<i>${permission}</i>${icon('chevron-down')}</span>
        <span>${icon(mark)}<i>${model}</i>${icon('chevron-down')}</span>
        <span class="effort"><b></b><i>中等</i>${icon('chevron-down')}</span>
        <div class="send">${icon('arrow-up')}${icon('stop')}</div>
      </div>
      <div class="references">
        <span>${icon('search')}搜索其他对话</span>
        <div class="result">${icon('codex', 'codex')}<div>方向键翻页<small>相册 · Codex</small></div></div>
        <div>${icon('pi', 'pi')}<div>索引优化<small>笔记 · Pi</small></div></div>
        <small>引用最近的消息，仍在当前对话发送</small>
      </div>
    </div>`
  desktop.innerHTML = `
    <div class="rail" aria-hidden="true">
      <div class="traffic"><i></i><i></i><i></i>${icon('sidebar')}</div>
      <div class="app-name"><img src="assets/stoat.png" alt="" width="24" height="24">Stoat</div>
      ${railRow('square-pen', '新对话', 'quick')}
      ${railRow('search', '搜索', 'quick')}
      <div class="rail-heading">项目 ${icon('plus')}</div>
      ${railRow('folder-open', '相册', 'folder')}
      ${railRow('codex', '方向键翻页', 'session first')}
      ${railRow('claude', '检查快捷键', 'session second')}
      ${railRow('terminal', '相册', 'session')}
      ${railRow('folder-open', '笔记', 'folder')}
      ${railRow('pi', '索引优化', 'session')}
      ${railRow('settings', '设置', 'settings')}
    </div>
    <div class="panes">
      <div class="pane left" id="codex-chat">
        ${title('codex', '方向键翻页')}
        <div class="thread">
          <p class="bubble">按左右键切换照片。</p>
          <p class="tool">${icon('terminal')} npm test ${icon('chevron-right')}</p>
          <p>加好了。按 ← 看上一张，按 → 看下一张。</p>
          <div class="change">${icon('file-code')}Gallery.tsx <ins>+18</ins><del>−2</del></div>
          <p class="bubble">改照片名的时候呢？</p>
          <p>输入框里只移动光标，不切照片。</p>
        </div>
        ${composer('codex', '工作区可写', 'GPT-5.4')}
        <div class="shell">${phoneTerminal.innerHTML}</div>
      </div>
      <div class="pane right">
        ${title('claude', '检查快捷键')}
        <div class="thread">
          <div class="prior">
            <p class="bubble">相册的快捷键有什么冲突？</p>
            <p>改照片名时，左右键也会翻页。建议在输入框获得焦点时，先停用翻页快捷键。</p>
          </div>
          <div class="follow">
            <p class="bubble">改好了，再帮我看一下。</p>
            <p class="tool">${icon('file-code')} Gallery.tsx ${icon('chevron-right')}</p>
            <p class="answer"></p>
          </div>
        </div>
        ${composer('claude', '手动确认', 'Sonnet')}
        <div class="shell">
          <div class="before-quote">
            <p><b>❯</b> 相册的快捷键有什么冲突？</p>
            <p>⏺ 改照片名时，左右键也会翻页。建议在输入框获得焦点时，先停用翻页快捷键。</p>
            <p>❯ ▍</p>
          </div>
          <p><b>❯</b> 改好了，再帮我看一下。</p>
          <p class="command"><em>⏺</em> <strong>Bash</strong>(npm run test -- Gallery)</p>
          <div class="output">  <ins>✓</ins> Gallery.test.tsx<br>  <ins>✓</ins> 按方向键切换照片<br>  <ins>✓</ins> 编辑文件名时不翻页<br><br>  Tests  <ins>2 passed</ins> (2)</div>
          <p class="conclusion">⏺ 现在改名时不会翻页了。两个用例都通过了。</p>
          <p class="prompt">❯ ▍</p>
        </div>
      </div>
      <div class="drop-zone"></div>
      <div class="divider" tabindex="0" role="separator" aria-orientation="vertical"
        aria-label="调整分屏宽度" aria-controls="codex-chat" aria-valuenow="50"
        title="拖动调整宽度，双击恢复等宽"></div>
    </div>
    <div class="pointer" aria-hidden="true">
      <div class="ghost">${icon('claude', 'claude')}检查快捷键</div>
      <svg viewBox="0 0 24 26" aria-hidden="true"><path d="M3.1 2.2 21.3 15c.9.7.6 1.9-.6 2l-8.5.1-5.6 6.1c-.7.9-1.9.5-2-.6L1.4 3.2c-.2-1.1.7-1.6 1.7-1Z" stroke="white" stroke-width="1.8" fill="#17243b" stroke-linejoin="round"/></svg>
    </div>`

  const find = selector => desktop.querySelector(selector)
  const hand = find('.pointer')
  const draft = find('.right .draft')
  const answer = find('.answer')
  const left = find('.left')
  const pane = find('.right')
  const panes = find('.panes')
  const view = find('.right .view-icon')
  const source = find('.second')
  const result = find('.right .result')
  const send = find('.right .send')
  const area = find('.right .line')

  function point(element, x = .5, y = .5) {
    const box = desktop.getBoundingClientRect()
    const target = element.getBoundingClientRect()
    return [target.x + target.width * x - box.x, target.y + target.height * y - box.y]
  }
  function move(from, to, fraction) {
    const t = Math.max(0, Math.min(fraction, 1))
    const eased = t * t * (3 - 2 * t)
    const [x, y] = from.map((n, i) => n + (to[i] - n) * eased)
    hand.style.transform = `translate3d(${x}px,${y}px,0)`
  }
  // Each frame derives entirely from the playhead so skipping, pausing and
  // replaying never leave a timeout or a stale conversation behind.
  function showTerminal(target, enabled) {
    if (target.classList.contains('terminal') === enabled) return
    target.classList.toggle('terminal', enabled)
    target.querySelector('.view-icon').setAttribute('aria-pressed', enabled)
  }

  function render(scene, t, views) {
    const drag = scene === 0
    const quote = scene === 1
    const cli = scene === 2
    const split = !drag || t >= 3.8
    const selected = quote && t >= 3.35 && t < 5.9
    const typing = selected && t >= 3.65
    const sent = (quote && t >= 5.9) || cli
    const terminal = views?.right ?? (cli && t >= 1.95)
    desktop.classList.toggle('split', split)
    desktop.classList.toggle('detail', !drag)
    desktop.classList.toggle('dragging', drag && t >= 1.55 && !split)
    desktop.classList.toggle('dropping', drag && t >= 2.85 && !split)
    desktop.classList.toggle('over-source', drag && t >= 1.2 && !split)
    pane.classList.toggle('quoting', quote && t >= 1.25 && t < 3.35)
    pane.classList.toggle('selected', selected)
    pane.classList.toggle('typing', typing)
    pane.classList.toggle('sent', sent)
    pane.classList.toggle('working', quote && t >= 5.9 && t < 8.05)
    showTerminal(left, views?.left ?? false)
    showTerminal(pane, terminal)
    pane.classList.toggle('has-output', terminal && (views || t >= 2.75))
    pane.classList.toggle('finished', terminal && (views || t >= 3.65))
    view.classList.toggle('highlighted', !views && cli && t >= 1.32 && t < 2.2)
    const text = typing ? '改好了，再帮我看一下。'.slice(0, 1 + Math.floor((t - 3.65) * 10)) : ''
    if (text !== draft.textContent) draft.textContent = text
    const reply = '现在改名时不会翻页了。两个用例都通过了。'
    const part = cli ? reply : reply.slice(0, Math.max(0, Math.floor((t - 6.4) * 13)))
    if (answer.textContent !== part) answer.textContent = part

    const visible = !views && (drag ? t > .45 && t < 4.5 : quote ? t > .18 && t < 6.2 : t > .4 && t < 3.2)
    hand.classList.toggle('visible', visible)
    hand.classList.toggle('press', drag ? t > 1.4 && t < 1.68
      : quote ? (t > 3.15 && t < 3.43) || (t > 5.73 && t < 6.01)
      : t > 1.8 && t < 2.08)
    if (!visible) return
    if (drag) {
      const row = point(source, .63)
      const edge = point(panes, .92, .43)
      if (t < 1.6) move(point(panes, .22, .69), row, (t - .45) / .83)
      else if (!split) move(row, edge, (t - 1.6) / 1.62)
      else move(edge, point(panes, .88, .56), (t - 3.8) / .65)
    } else if (quote) {
      const input = point(area, .28)
      const choice = point(result, .4)
      if (t < 1.5) move(point(pane, .64, .42), input, (t - .2) / .88)
      else if (t < 3.35) move(input, choice, (t - 1.65) / .9)
      else if (t < 4.6) move(choice, input, (t - 3.35) / .55)
      else move(input, point(send), (t - 4.7) / .85)
    } else {
      const middle = point(pane, .64, .53)
      const button = point(view)
      if (t < 2.25) move(middle, button, (t - .4) / 1.02)
      else move(button, middle, (t - 2.25) / .85)
    }
  }
  return render
}

function setupPlayer() {
  const stage = document.querySelector('.showcase')
  const theater = document.querySelector('#theater')
  const captions = [
    '从侧栏拖入会话即可分屏。拖动分隔线可以调整宽度。',
    '输入 @，选中另一段本机对话。最近的问答会随消息一起发出。',
    '点击窗格右上角的图标，在对话和终端之间切换。'
  ]
  const lengths = [6.65, 10.25, 6.85]
  const stills = [5.4, 4.83, 5.2]
  const render = createWorkspace()
  const controls = stage.querySelector('.demo-controls')
  const chapters = [...stage.querySelectorAll('.chapters button')]
  const caption = stage.querySelector('.caption')
  const play = stage.querySelector('#play')
  const seek = document.createElement('input')
  seek.type = 'range'
  seek.className = 'timeline'
  seek.setAttribute('aria-label', '当前演示片段的进度')
  seek.min = 0
  seek.max = 100
  seek.step = 1
  stage.querySelector('figcaption').before(seek)

  let views = null
  let scene = 0
  let time = reduced.matches ? stills[0] : 0
  let running = !reduced.matches
  let continuous = true
  let onScreen = false
  let frame = 0
  let last = 0

  function draw() {
    const progress = time / lengths[scene]
    const state = running ? 'pause' : progress >= 1 ? 'again' : 'play'
    if (state !== play.dataset.state) {
      play.dataset.state = state
      play.title = { pause: '暂停演示', play: '继续播放', again: '重新播放' }[state]
      play.setAttribute('aria-label', play.title)
    }
    controls.style.setProperty('--progress', progress)
    seek.style.setProperty('--played', (progress * 100) + '%')
    seek.value = Math.round(progress * 100)
    render(scene, time, views)
  }

  function chapter(index) {
    views = null
    scene = index
    time = 0
    chapters.forEach((item, i) => item.setAttribute('aria-pressed', index === i))
    controls.style.setProperty('--chapter', index)
    caption.textContent = captions[index]
  }

  function tick(now) {
    if (last) time += Math.min(.1, (now - last) / 1000)
    last = now
    if (time >= lengths[scene]) {
      if (continuous && scene < lengths.length - 1) chapter(scene + 1)
      else {
        time = lengths[scene]
        running = false
      }
    }
    draw()
    if (running) frame = requestAnimationFrame(tick)
  }

  function sync() {
    cancelAnimationFrame(frame)
    last = 0
    draw()
    if (running && onScreen && !document.hidden && !pair.open) frame = requestAnimationFrame(tick)
  }
  chapters.forEach((button, i) => {
    button.addEventListener('click', () => {
      const bounds = stage.getBoundingClientRect()
      if (!theater.open && (bounds.bottom > innerHeight || bounds.top < 0)) {
        stage.scrollIntoView({ block: bounds.height < innerHeight ? 'center' : 'start' })
      }
      chapter(i)
      continuous = false
      running = !reduced.matches
      if (!running) time = stills[scene]
      sync()
    })
  })
  for (const side of ['left', 'right']) {
    const button = stage.querySelector('.' + side + ' .view-icon')
    button.addEventListener('click', () => {
      running = false
      if (!views) {
        // Stop any pending drag before handing over the window.
        if (scene === 0 && time < 3.8) time = 0
        views = { left: false, right: stage.querySelector('.right').classList.contains('terminal') }
      }
      views[side] = !views[side]
      sync()
    })
  }
  play.addEventListener('click', () => {
    views = null
    if (reduced.matches && time === stills[scene]) time = 0
    if (time >= lengths[scene]) chapter(continuous ? 0 : scene)
    running = !running
    sync()
  })
  seek.addEventListener('input', () => {
    views = null
    time = Number(seek.value) * lengths[scene] / 100
    running = false
    sync()
  })
  reduced.addEventListener('change', () => {
    if (!reduced.matches) return
    time = stills[scene]
    running = false
    sync()
  })
  document.addEventListener('visibilitychange', sync)
  pair.addEventListener('close', sync)
  document.querySelector('#how').addEventListener('click', sync)
  new IntersectionObserver(([entry]) => {
    onScreen = entry.isIntersecting
    sync()
  }, { threshold: .12 }).observe(stage.querySelector('.desktop'))

  const zoom = stage.querySelector('.zoom')
  const spacer = document.createElement('div')
  zoom.addEventListener('click', () => {
    spacer.style.height = stage.offsetHeight + 'px'
    stage.replaceWith(spacer)
    theater.append(stage)
    theater.showModal()
    sync()
  })
  theater.addEventListener('close', () => {
    spacer.replaceWith(stage)
    zoom.focus({ preventScroll: true })
    sync()
  })
  setupDivider(stage, () => {
    running = false
    sync()
  })
  const layout = new ResizeObserver(() => draw())
  layout.observe(stage)
  layout.observe(stage.querySelector('.pane.right'))
  stage.addEventListener('transitionend', event => {
    if (!running && ['width', 'transform', 'margin-left'].includes(event.propertyName)) draw()
  })
  sync()
}

// Keep the divider operable by touch, mouse and the same arrow keys as a splitter.
function setupDivider(stage, pause) {
  const panes = stage.querySelector('.panes')
  const divider = panes.querySelector('.divider')
  let width = 50
  let limit = 32

  function resize(value) {
    width = Math.round(Math.max(limit, Math.min(100 - limit, value)))
    panes.style.setProperty('--split', width + '%')
    divider.setAttribute('aria-valuenow', width)
  }
  new ResizeObserver(([entry]) => {
    const w = entry.contentRect.width
    if (!w) return
    limit = Math.min(46, Math.max(29, Math.ceil(23000 / w)))
    divider.setAttribute('aria-valuemin', limit)
    divider.setAttribute('aria-valuemax', 100 - limit)
    resize(width)
  }).observe(panes)

  divider.addEventListener('pointerdown', event => {
    if (event.button || !event.isPrimary) return
    pause()
    divider.setPointerCapture(event.pointerId)
    panes.classList.add('resizing')
  })
  divider.addEventListener('pointermove', event => {
    if (!divider.hasPointerCapture(event.pointerId)) return
    const box = panes.getBoundingClientRect()
    resize((event.clientX - box.left) / box.width * 100)
  })
  divider.addEventListener('lostpointercapture', () => panes.classList.remove('resizing'))
  divider.addEventListener('dblclick', () => resize(50))
  divider.addEventListener('keydown', event => {
    const sizes = { ArrowLeft: width - 3, ArrowRight: width + 3, Home: limit, End: 100 - limit, Enter: 50 }
    if (!Object.hasOwn(sizes, event.key)) return
    event.preventDefault()
    pause()
    resize(sizes[event.key])
  })
}

setupPlayer()
