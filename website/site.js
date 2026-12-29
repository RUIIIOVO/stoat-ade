const menu = document.querySelector('.menu')
const header = document.querySelector('header')
menu.hidden = false

function setMenu(open) {
  menu.setAttribute('aria-expanded', open)
}
menu.addEventListener('click', () => setMenu(menu.getAttribute('aria-expanded') !== 'true'))
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) setMenu(false)
})
header.addEventListener('focusout', event => {
  if (event.relatedTarget && !header.contains(event.relatedTarget)) setMenu(false)
})
header.addEventListener('keydown', event => {
  if (event.key === 'Escape' && menu.getAttribute('aria-expanded') === 'true') {
    setMenu(false)
    menu.focus()
  }
})

// Open a linked answer even if the visitor closed it earlier.
function showAnswer(hash) {
  const answer = document.getElementById(hash.slice(1))
  if (answer instanceof HTMLDetailsElement) answer.open = true
}
document.querySelectorAll('a[href^="#"]').forEach(link => {
  link.addEventListener('click', () => showAnswer(link.hash))
})
window.addEventListener('hashchange', () => showAnswer(location.hash))
showAnswer(location.hash)

const preview = document.querySelector('.window')
const caption = document.querySelector('figcaption p')
const scenes = {
  workspace: [preview.firstElementChild.alt, caption.textContent],
  cli: ['同一段 Codex 对话切换到终端视图，右侧的独立终端保持原样', '在同一会话里切换对话和终端，处理登录或审批后再回到对话。'],
  search: ['搜索面板按主机和目录列出会话', '同时搜索目录、会话和操作。选中会话，就能回到原来的窗格。'],
  remote: ['从侧边栏选择 Mac mini，在远程主机上运行构建任务', '通过 SSH 连接远程主机。断开连接后，任务仍在远程主机上运行。'],
}
const buttons = document.querySelectorAll('.switcher button')
const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)')
let selection = 'workspace'
let pending = null

async function selectScene(name) {
  if (pending?.name === name) return
  if (name === selection) {
    pending = null
    caption.textContent = scenes[name][1]
    return
  }
  const request = { name }
  pending = request
  const image = new Image(1440, 900)
  image.src = 'assets/' + name + '.webp'
  image.alt = scenes[name][0]
  try {
    await image.decode()
  } catch {
    if (pending === request) {
      pending = null
      caption.textContent = '界面图片未能加载，请重新选择。'
    }
    return
  }
  if (pending !== request) return
  pending = null
  selection = name
  buttons.forEach(button => button.setAttribute('aria-pressed', button.dataset.scene === name))
  preview.replaceChildren(image)
  caption.textContent = scenes[name][1]
  if (!reduceMotion.matches) image.animate([{ opacity: .55 }, { opacity: 1 }], { duration: 190, easing: 'ease-out' })
}
buttons.forEach(button => button.addEventListener('click', () => selectScene(button.dataset.scene)))
document.querySelector('.tools').hidden = false

const dialog = document.querySelector('dialog')
const full = dialog.querySelector('.full')
function zoom() {
  full.replaceChildren(preview.firstElementChild.cloneNode())
  dialog.showModal()
  // On narrow screens, open on the active conversation or the search panel.
  const focus = selection === 'search' ? 0.5 : 0.39
  full.scrollTo({ left: full.scrollWidth * focus - full.clientWidth / 2, top: 0 })
}
preview.dataset.zoom = ''
preview.addEventListener('click', zoom)
document.querySelector('.enlarge').addEventListener('click', zoom)
dialog.addEventListener('click', event => {
  if (event.target === dialog) dialog.close()
})
