// The office's side panel: a same-origin frame on the existing chat in embed mode, so that sending, orders,
// pins, files and permissions stay one implementation. See CONTRACT.md.

const PHONE = '(max-width:640px)' // the office page's own phone width (office.css)
const CSS = `
.chat-panel{position:fixed;top:0;right:0;bottom:0;z-index:50;width:min(560px,100vw);display:flex;flex-direction:column;
  background:#0f1420;color:#e6ebf5;border-left:1px solid #263149;box-shadow:-12px 0 36px rgba(0,0,0,.45);font:14px/1.45 system-ui,sans-serif}
.chat-panel[hidden]{display:none}
.chat-panel-bar{display:flex;align-items:center;gap:8px;padding:4px 8px 4px 16px;border-bottom:1px solid #263149;background:#161d2c}
.chat-panel-bar h2{flex:1;min-width:0;margin:0;font-size:12px;font-weight:600;color:#93a0b8;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.chat-panel-bar button{background:none;border:1px solid #263149;border-radius:8px;color:#e6ebf5;cursor:pointer;font:inherit;min-width:36px;min-height:32px}
.chat-panel iframe{flex:1;width:100%;min-height:0;border:0;color-scheme:dark}
@media ${PHONE}{.chat-panel{width:100vw;height:100dvh;bottom:auto;border-left:0}}
`

// Ids of ships and operations are positive integers; anything else never reaches the address.
const validId = v => /^[1-9]\d{0,14}$/.test(String(v))

export function createPanel(el) {
  if (!document.getElementById('chat-panel-css')) {
    const style = document.createElement('style')
    style.id = 'chat-panel-css'
    style.textContent = CSS
    document.head.append(style)
  }
  el.classList.add('chat-panel')
  el.hidden = true
  el.setAttribute('role', 'dialog')
  el.setAttribute('aria-labelledby', 'chat-panel-title')

  const bar = document.createElement('div')
  bar.className = 'chat-panel-bar'
  const title = document.createElement('h2')
  title.id = 'chat-panel-title'
  const shut = document.createElement('button')
  shut.type = 'button'
  shut.textContent = '✕'
  shut.title = 'Close (Esc)'
  shut.setAttribute('aria-label', 'Close the conversation')
  bar.append(title, shut)
  el.replaceChildren(bar)

  const listeners = new Set()
  const drafts = new Map() // what was typed and not sent, per address
  const phone = matchMedia(PHONE)
  // `asked` is the address the frame was opened with; `url` the channel it shows now (a link can lead away).
  let frame = null, url = null, asked = null, restored = false, opener = null, inerted = []

  const composer = () => frame?.contentDocument?.getElementById('t')
  // A recipient filled in by the page is not something he typed.
  const typed = box => box.value === box.dataset.auto ? '' : box.value

  function keepDraft() {
    const box = composer()
    // Before this frame has its draft back, an empty box means nothing.
    if (!box || !restored) return
    typed(box) ? drafts.set(url, box.value) : drafts.delete(url)
  }

  // On a phone the panel covers the office: the rest is out of reach until it closes.
  function modal() {
    for (const e of inerted) e.inert = false
    inerted = []
    const on = !el.hidden && phone.matches
    el.setAttribute('aria-modal', String(on))
    if (!on) return
    inerted = [...el.parentElement.children].filter(e => e !== el && !e.inert)
    for (const e of inerted) e.inert = true
  }
  phone.addEventListener('change', modal)

  function show(next, label) {
    if (el.hidden) opener = document.activeElement
    el.hidden = false
    modal()
    if (next === url) return frame.focus()
    keepDraft()
    url = asked = next
    restored = false
    title.textContent = label
    // A new frame each time: changing the address of one would add to the browser's history.
    frame?.remove()
    frame = document.createElement('iframe')
    frame.title = label
    frame.src = next
    const mine = frame
    frame.addEventListener('load', () => {
      const box = composer()
      if (frame !== mine || !box) return
      if (drafts.has(next) && !typed(box)) box.value = drafts.get(next)
      restored = true
    })
    el.append(frame)
    frame.focus()
  }

  function close() {
    if (el.hidden) return
    keepDraft()
    el.hidden = true
    modal()
    // Gone with its socket and animations: nothing runs behind a closed panel.
    frame?.remove()
    frame = url = asked = null
    focusScene()
    for (const fn of listeners) fn()
  }

  // Back to where the keyboard was; the scene when that was nowhere in particular.
  function focusScene() {
    if (opener?.isConnected && opener !== document.body && !el.contains(opener) && opener.getClientRects().length) {
      opener.focus()
      if (document.activeElement === opener) return
    }
    const scene = document.getElementById('scene')
    if (!scene) return
    if (!scene.hasAttribute('tabindex')) scene.tabIndex = -1
    scene.focus({ preventScroll: true })
  }

  shut.addEventListener('click', close)
  addEventListener('message', e => {
    if (e.origin !== location.origin || !frame || e.source !== frame.contentWindow) return
    if (e.data?.type === 'admiralty-panel-close') close()
    else if (e.data?.type === 'admiralty-panel-title' && typeof e.data.text === 'string') {
      title.textContent = frame.title = e.data.text
      const next = validId(e.data.at) ? `/?embed=1&op=${e.data.at}` : asked
      // The restored draft leaves with the composer: kept here too, it would come back once sent.
      if (next !== url && url === asked && restored) drafts.delete(url)
      url = next
    }
  })
  // Keys typed in the panel are not the office's shortcuts.
  el.addEventListener('keydown', e => {
    e.stopPropagation()
    if (e.key === 'Escape') { e.preventDefault(); close() }
  })
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && !e.defaultPrevented && !el.hidden) { e.preventDefault(); close() }
  })

  return {
    openShip(shipId, opId) {
      if (!validId(shipId) || (opId != null && !validId(opId))) return false
      const op = opId != null ? `&op=${opId}` : ''
      show(`/?embed=1${op}&ship=${shipId}`, opId != null ? 'Messages in this operation' : 'Direct line')
      return true
    },
    openOperation(opId) {
      if (!validId(opId)) return false
      show(`/?embed=1&op=${opId}`, 'Operation')
      return true
    },
    close,
    isOpen: () => !el.hidden,
    on(kind, fn) {
      if (kind !== 'close') return () => {}
      listeners.add(fn)
      return () => listeners.delete(fn)
    },
  }
}
