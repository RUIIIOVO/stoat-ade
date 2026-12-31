const icon = (name, className = '') =>
  `<svg class="${className}" aria-hidden="true"><use href="#i-${name}"/></svg>`

const reduced = matchMedia('(prefers-reduced-motion: reduce)')
const root = document.documentElement
const theme = document.querySelector('#theme')

function updateTheme() {
  const dark = root.dataset.theme === 'dark'
  // Load the second landscape only when the visitor switches themes.
  if (dark) document.querySelector('.night').classList.add('loaded')
  const label = dark ? '切换到浅色' : '切换到深色'
  theme.title = label
  theme.setAttribute('aria-label', label)
  document.querySelector('meta[name=theme-color]').content = dark ? '#091634' : '#eff7ff'
}
theme.addEventListener('click', () => {
  root.dataset.theme = root.dataset.theme === 'dark' ? 'light' : 'dark'
  updateTheme()
  try { localStorage.setItem('stoat-appearance', root.dataset.theme) } catch {}
})
updateTheme()

const menu = document.querySelector('#menu')
function closeNav() {
  menu.setAttribute('aria-expanded', 'false')
}
menu.addEventListener('click', () => {
  menu.setAttribute('aria-expanded', menu.getAttribute('aria-expanded') !== 'true')
})
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) closeNav()
})
document.addEventListener('focusin', event => {
  if (!event.target.closest('#menu, #nav')) closeNav()
})
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && menu.getAttribute('aria-expanded') === 'true') {
    closeNav()
    menu.focus()
  }
})

const pair = document.querySelector('#pair')
document.querySelector('#how').addEventListener('click', () => pair.showModal())
for (const modal of document.querySelectorAll('dialog')) {
  modal.addEventListener('click', event => {
    if (event.target !== modal) return
    const box = modal.getBoundingClientRect()
    if (event.clientX < box.left || event.clientX > box.right ||
        event.clientY < box.top || event.clientY > box.bottom) modal.close()
  })
}

const phoneTerminal = document.querySelector('.phone-term')
const phoneChat = document.querySelector('.phone-chat')
phoneTerminal.innerHTML = `<p><b>›</b> 按左右键切换照片。</p>
  <p>• Edited <strong>Gallery.tsx</strong> <ins>+18</ins> <del>−2</del></p>
  <p>• 加好了。按 ← 看上一张，按 → 看下一张。</p>
  <p><b>›</b> 改照片名的时候呢？</p>
  <p>• 输入框里只移动光标，不切照片。</p><p><b>›</b> ▎</p>`

const phoneButtons = document.querySelectorAll('.phone-view')
function togglePhone() {
  phoneChat.hidden = !phoneChat.hidden
  phoneTerminal.hidden = !phoneChat.hidden
  const action = phoneChat.hidden ? '切换到对话' : '切换到终端'
  for (const button of phoneButtons) {
    button.setAttribute('aria-label', action)
    button.querySelector('use').setAttribute('href', phoneChat.hidden ? '#i-message-square' : '#i-terminal')
  }
  document.querySelector('.switch-view span').textContent = action
}
phoneButtons.forEach(button => button.addEventListener('click', togglePhone))

// This preview only listens for keys while focus is inside the sample picker.
function setupPicker() {
  const projects = ['相册', '笔记']
  const programs = [
    ['Codex', 'codex', '1'], ['Claude Code', 'claude', '2'],
    ['Pi', 'pi', '3'], ['终端', 'terminal', '0']
  ]
  const picker = document.querySelector('#picker')
  const hint = document.querySelector('.picker-stage .hint')
  const trigger = document.querySelector('#try-key')
  const windows = navigator.platform.startsWith('Win')
  if (windows) document.querySelector('.modifier').textContent = 'Ctrl'
  let project = 0
  let mode = 'programs'
  let active = 0

  function projectRow(index, suffix) {
    const key = mode === 'projects' ? 'data-key="project"' : ''
    return `<button class="choice project" data-project="${index}" ${key}>${icon('folder-open')}
      <span>${projects[index]}<small>~/Projects/${projects[index]}</small></span>${suffix}</button>`
  }

  function select(index) {
    const options = picker.querySelectorAll('.choice[data-key]')
    active = (index + options.length) % options.length
    options.forEach((row, i) => row.classList.toggle('chosen', i === active))
    const row = options[active]
    const marker = picker.querySelector('.highlight')
    marker.style.height = row.offsetHeight + 'px'
    marker.style.transform = `translateY(${row.offsetTop}px)`
  }

  function show(next, focus = true) {
    mode = next
    let body
    if (mode === 'programs') {
      body = projectRow(project, '<kbd>F</kbd>') + programs.map(([name, mark, key]) =>
        `<button class="choice" data-key="${key}">${icon(mark, mark)}${name}<kbd>${key}</kbd></button>`
      ).join('')
      hint.textContent = '点击选项，或在演示区按对应的键。'
    } else if (mode === 'projects') {
      body = `<button class="choice project back-choice" data-back>${icon('arrow-left')}选择项目</button>` +
        projects.map((_, index) =>
          projectRow(index, index === project ? icon('check') : '')
        ).join('')
      hint.textContent = '用 ↑ ↓ 选择项目，按回车确认。'
    } else {
      const [name, mark] = programs.find(([, , key]) => key === mode)
      body = `<div class="launched">${icon(mark, mark)}
        <strong>${mode === '0' ? '终端' : '与 ' + name + ' 开始对话'}</strong>
        <small>~/Projects/${projects[project]}</small>
        <button class="link" data-back>${icon('arrow-left')}再选一次</button></div>`
      hint.textContent = `示例项目「${projects[project]}」 · ${name}`
    }
    picker.innerHTML = `<div class="choice-list"><div class="highlight"></div>${body}</div>`
    if (mode === 'programs' || mode === 'projects') select(mode === 'projects' ? project : 0)
    if (focus) picker.focus({ preventScroll: true })
  }

  function hover(event) {
    const row = event.target.closest('.choice[data-key]')
    if (row) select([...picker.querySelectorAll('.choice[data-key]')].indexOf(row))
  }

  let timers = []
  function stopDemo() {
    timers.forEach(clearTimeout)
    timers = []
    picker.classList.remove('opening')
    document.querySelectorAll('#keyboard .pressed').forEach(el => el.classList.remove('pressed'))
  }
  picker.addEventListener('pointermove', hover)
  picker.addEventListener('focusin', hover)
  picker.addEventListener('click', event => {
    const row = event.target.closest('button')
    if (!row) return
    stopDemo()
    if (row.hasAttribute('data-back')) show('programs')
    else if (mode === 'projects') {
      project = Number(row.dataset.project)
      show('programs')
    } else show(row.dataset.key || 'projects')
  })
  picker.addEventListener('keydown', event => {
    if (event.metaKey || event.altKey || event.ctrlKey || event.isComposing) return
    stopDemo()
    const key = event.key.toLowerCase()
    if (key === 'escape') show('programs')
    else if (mode === 'programs' && key === 'f') show('projects')
    else if (mode === 'programs' && programs.some(program => program[2] === key)) show(key)
    else if (key === 'arrowup' || key === 'arrowdown') {
      const rows = picker.querySelectorAll('.choice[data-key]')
      if (!rows.length) return
      select(active + (key === 'arrowup' ? -1 : 1))
      rows[active].focus({ preventScroll: true })
    } else if (key === 'enter' && event.target === picker) {
      const target = picker.querySelector('.chosen') || picker.querySelector('[data-back]')
      target?.click()
    } else return
    event.preventDefault()
  })
  trigger.addEventListener('click', () => {
    stopDemo()
    show('programs')
    picker.scrollIntoView({ block: 'center' })
    if (reduced.matches) {
      show('1')
      return
    }
    const [modifier, t, one] = document.querySelectorAll('#keyboard .copy kbd')
    const later = (delay, callback) => timers.push(setTimeout(callback, delay))
    hint.textContent = '打开新对话'
    modifier.classList.add('pressed')
    t.classList.add('pressed')
    picker.classList.add('opening')
    later(680, () => {
      modifier.classList.remove('pressed')
      t.classList.remove('pressed')
      hint.textContent = '按 1 选择 Codex'
    })
    later(1300, () => {
      one.classList.add('pressed')
      picker.querySelector('[data-key="1"] kbd').classList.add('pressed')
    })
    later(1730, () => {
      stopDemo()
      show('1', false)
    })
  })
  show('programs', false)
  new ResizeObserver(() => {
    if (picker.querySelector('.chosen')) select(active)
  }).observe(picker)
}
setupPicker()
