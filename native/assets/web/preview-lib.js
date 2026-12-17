
const visible = (el) => el.getClientRects().length > 0
const REF = /^(?:ref=)?(e\d+)$/
const words = (el) => ((el.innerText != null ? el.innerText : el.textContent) || el.value || '').replace(/\s+/g, ' ').trim()
const find = (target) => {
  if (!target) return null
  const ref = REF.exec(target.trim())
  if (ref) return document.querySelector('[data-step-ref="' + ref[1] + '"]')
  if (target.startsWith('text=')) {
    const want = target.slice(5).replace(/\s+/g, ' ').trim().toLowerCase()
    if (!want) return null
    const all = Array.from(document.querySelectorAll('a, button, [role=button], input, textarea, select, label, summary, [onclick], h1, h2, h3, h4, li, td, th, span, p, div')).filter(visible)
    const exact = all.filter((el) => words(el).toLowerCase() === want)
    if (exact.length) return exact[0]
    const loose = all.filter((el) => words(el).toLowerCase().includes(want))
    loose.sort((a, b) => words(a).length - words(b).length)
    return loose[0] || null
  }
  return document.querySelector(target)
}
const must = (target) => {
  const el = find(target)
  if (el) return el
  if (REF.test(target.trim())) throw new Error('"' + target + '" is not on the page any more: it changed since it was read. Its outline, read again, has the refs as they are now.')
  throw new Error('Nothing on the page matches "' + target + '".')
}
const clip = (s, n) => (s.length > n ? s.slice(0, n) + '\n…[' + (s.length - n) + ' more characters not shown]' : s)
const pause = (ms) => new Promise((r) => setTimeout(r, ms))

const presence = (who) => {
  const old = window.__stepAgent
  if (old && old.root && old.root.isConnected) { old.retag(who); old.wake(); return old }
  const tr = (px, py) => 'translate(' + px + 'px,' + py + 'px)'
  const root = document.createElement('div')
  root.id = '__step_presence'
  Object.assign(root.style, { position: 'fixed', left: '0', top: '0', width: '0', height: '0', zIndex: '2147483647', pointerEvents: 'none', transition: 'opacity 500ms' })
  const cur = document.createElement('div')
  Object.assign(cur.style, { position: 'fixed', left: '0', top: '0', pointerEvents: 'none', willChange: 'transform' })
  cur.innerHTML = '<svg width="22" height="26" viewBox="0 0 22 26" style="display:block;filter:drop-shadow(0 1px 2px rgba(0,0,0,.4))"><path d="M2 2 L2 20 L7 15.5 L10.5 23 L14 21.5 L10.5 14 L17 14 Z" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/></svg>'
  const tag = document.createElement('div')
  Object.assign(tag.style, { position: 'absolute', left: '18px', top: '20px', color: '#fff', font: '500 12px/1.4 system-ui, sans-serif', padding: '2px 8px', borderRadius: '999px', whiteSpace: 'nowrap', boxShadow: '0 1px 3px rgba(0,0,0,.3)' })
  cur.appendChild(tag)
  const ring = document.createElement('div')
  Object.assign(ring.style, { position: 'fixed', left: '0', top: '0', width: '0', height: '0', borderWidth: '2px', borderStyle: 'solid', borderRadius: '6px', opacity: '0', pointerEvents: 'none', transition: 'opacity 180ms, left 200ms, top 200ms, width 200ms, height 200ms' })
  root.append(ring, cur)
  ;(document.body || document.documentElement).appendChild(root)
  let x = window.innerWidth / 2, y = window.innerHeight / 2
  try { const m = JSON.parse(sessionStorage.getItem('__step_cursor') || 'null'); if (m && m.x >= 0 && m.y >= 0 && m.x <= window.innerWidth && m.y <= window.innerHeight) { x = m.x; y = m.y } } catch {}
  cur.style.transform = tr(x, y)
  const remember = () => { try { sessionStorage.setItem('__step_cursor', JSON.stringify({ x, y })) } catch {} }
  let ringTimer = 0, idleTimer = 0, color = who.color
  const agent = {
    root,
    retag(w) { color = w.color; tag.textContent = w.name; tag.style.background = w.color; ring.style.borderColor = w.color; ring.style.boxShadow = '0 0 0 4px ' + w.color + '33'; cur.querySelector('path').setAttribute('fill', w.color) },
    wake() { root.style.opacity = '1'; clearTimeout(idleTimer); idleTimer = setTimeout(() => { root.style.opacity = '0' }, 9000) },
    /** Travels to the element along a slight arc, slower the farther it is; a small pause once there, the way a hand settles. */
    moveTo(el) {
      agent.wake()
      const r = el.getBoundingClientRect()
      const tx = r.left + Math.min(r.width / 2, 140), ty = r.top + r.height / 2
      const dx = tx - x, dy = ty - y, d = Math.hypot(dx, dy)
      if (d < 2) { x = tx; y = ty; return pause(40) }
      const dur = Math.min(620, 200 + d * 0.5)
      const bend = Math.min(56, d * 0.18), nx = -dy / d, ny = dx / d
      const mx = x + dx / 2 + nx * bend, my = y + dy / 2 + ny * bend
      const anim = cur.animate([{ transform: tr(x, y) }, { transform: tr(mx, my), offset: 0.5 }, { transform: tr(tx, ty) }], { duration: dur, easing: 'cubic-bezier(.3,.7,.25,1)' })
      return new Promise((res) => { anim.onfinish = () => { x = tx; y = ty; cur.style.transform = tr(x, y); remember(); setTimeout(res, 60) } })
    },
    /** Presses down and lets a ripple out at the tip, so a click can be seen. */
    press() {
      agent.wake()
      cur.animate([{ transform: tr(x, y) + ' scale(1)' }, { transform: tr(x, y) + ' scale(0.8)', offset: 0.4 }, { transform: tr(x, y) + ' scale(1)' }], { duration: 260, easing: 'ease-out' })
      const rp = document.createElement('div')
      Object.assign(rp.style, { position: 'fixed', left: (x - 7) + 'px', top: (y - 7) + 'px', width: '14px', height: '14px', borderRadius: '50%', borderWidth: '2px', borderStyle: 'solid', borderColor: color, background: color + '55', pointerEvents: 'none' })
      root.appendChild(rp)
      rp.animate([{ transform: 'scale(0.6)', opacity: 0.95 }, { transform: 'scale(5)', opacity: 0 }], { duration: 560, easing: 'ease-out' }).onfinish = () => rp.remove()
      return pause(50)
    },
    /** Lights the element up; stays lit while something goes on with it. */
    ring(el, ms) {
      agent.wake()
      const r = el.getBoundingClientRect()
      Object.assign(ring.style, { left: (r.left - 3) + 'px', top: (r.top - 3) + 'px', width: (r.width + 6) + 'px', height: (r.height + 6) + 'px', opacity: '1' })
      clearTimeout(ringTimer)
      ringTimer = setTimeout(() => { ring.style.opacity = '0' }, ms || 1500)
    },
    /** The cursor drifts with the page as it scrolls, the way a hand on a wheel would. */
    drift(dy) {
      agent.wake()
      const ty = Math.max(24, Math.min(window.innerHeight - 24, y + dy))
      const anim = cur.animate([{ transform: tr(x, y) }, { transform: tr(x, ty) }], { duration: 260, easing: 'ease-in-out' })
      return new Promise((res) => { anim.onfinish = () => { y = ty; cur.style.transform = tr(x, y); remember(); res() } })
    },
    hide() { root.style.visibility = 'hidden' },
    show() { root.style.visibility = ''; agent.wake() },
    flash() {
      const f = document.createElement('div')
      Object.assign(f.style, { position: 'fixed', inset: '0', background: '#fff', opacity: '0.35', pointerEvents: 'none', zIndex: '2147483646', transition: 'opacity 260ms' })
      ;(document.body || document.documentElement).appendChild(f)
      requestAnimationFrame(() => { f.style.opacity = '0' })
      setTimeout(() => f.remove(), 320)
    }
  }
  agent.retag(who)
  agent.wake()
  window.__stepAgent = agent
  return agent
}

const INTERACTIVE = 'a[href],button,input:not([type=hidden]),textarea,select,summary,[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=radio],[role=switch],[role=option],[role=combobox],[role=textbox],[contenteditable=""],[contenteditable=true]'
const short = (s, n) => (s.length > n ? s.slice(0, n - 1) + '…' : s)
const refOf = (el) => {
  let r = el.getAttribute('data-step-ref')
  if (!r) { r = 'e' + window.__stepRefN++; el.setAttribute('data-step-ref', r) }
  return r
}
const nameOf = (el) => {
  const aria = el.getAttribute('aria-label')
  if (aria && aria.trim()) return aria.trim()
  const by = el.getAttribute('aria-labelledby')
  if (by) { const t = by.split(/\s+/).map((id) => { const n = document.getElementById(id); return n ? words(n) : '' }).join(' ').trim(); if (t) return t }
  if (el.labels && el.labels[0]) return words(el.labels[0])
  if (el.tagName !== 'INPUT' && el.tagName !== 'SELECT' && el.tagName !== 'TEXTAREA') { const w = words(el); if (w) return w }
  const img = el.querySelector && el.querySelector('img[alt]')
  if (img && img.alt) return img.alt
  return (el.title || el.placeholder || (el.type === 'submit' || el.type === 'button' ? el.value : '') || '').trim()
}
const where = (a) => { try { const u = new URL(a.href); return u.origin === location.origin ? u.pathname + u.search + u.hash : u.href } catch { return a.getAttribute('href') || '' } }
const describe = (el) => {
  const tag = el.tagName.toLowerCase(), role = el.getAttribute('role'), type = (el.getAttribute('type') || '').toLowerCase()
  let kind
  if (tag === 'a') kind = 'link'
  else if (tag === 'button' || role === 'button' || (tag === 'input' && (type === 'submit' || type === 'button' || type === 'reset'))) kind = 'button'
  else if (tag === 'select' || tag === 'textarea' || tag === 'summary') kind = tag
  else if (tag === 'input') kind = type === 'checkbox' || type === 'radio' ? type : 'field' + (type && type !== 'text' ? '[' + type + ']' : '')
  else kind = role || (el.isContentEditable ? 'editable' : tag)
  let line = '[' + refOf(el) + '] ' + kind
  const name = short(nameOf(el).replace(/\s+/g, ' '), 80)
  if (name) line += ' "' + name + '"'
  if (tag === 'a') line += ' -> ' + short(where(el), 100)
  const bits = []
  if (tag === 'input' || tag === 'textarea') {
    if (el.name) bits.push('name=' + el.name)
    if (el.placeholder && el.placeholder !== name) bits.push('placeholder="' + short(el.placeholder, 40) + '"')
    if (type !== 'password' && el.value && !['checkbox', 'radio', 'submit', 'button', 'reset'].includes(type)) bits.push('value="' + short(String(el.value), 60) + '"')
    if (el.required) bits.push('required')
  }
  if (tag === 'select') { const o = el.selectedOptions && el.selectedOptions[0]; if (o) bits.push('selected="' + short(o.text.trim(), 40) + '"'); bits.push(el.options.length + ' options') }
  if (el.checked || el.getAttribute('aria-checked') === 'true' || el.getAttribute('aria-selected') === 'true' || el.getAttribute('aria-pressed') === 'true') bits.push('checked')
  if (el.disabled || el.getAttribute('aria-disabled') === 'true') bits.push('disabled')
  const ex = el.getAttribute('aria-expanded')
  if (ex) bits.push(ex === 'true' ? 'expanded' : 'collapsed')
  const r = el.getBoundingClientRect()
  if (r.bottom < 0 || r.top > innerHeight) bits.push('offscreen')
  return line + (bits.length ? ' ' + bits.join(' ') : '')
}
const snapshot = (root, max) => {
  const lines = ['title: ' + document.title, 'url: ' + location.href]
  const dialog = document.querySelector('dialog[open], [aria-modal=true]')
  if (dialog) lines.push('dialog open: "' + short(nameOf(dialog) || words(dialog), 80) + '"')
  let size = 0, full = false, run = '', mute = 0
  const add = (l) => {
    if (full) return
    if (size + l.length > max) { full = true; lines.push('…[more below: read one part of the page with a target]'); return }
    lines.push(l)
    size += l.length + 1
  }
  const flush = () => { const t = run.replace(/\s+/g, ' ').trim(); run = ''; if (t) add('text: ' + short(t, 160)) }
  const walk = (node) => {
    for (const ch of node.childNodes) {
      if (full) return
      if (ch.nodeType === 3) { if (!mute) run += ch.textContent; continue }
      if (ch.nodeType !== 1) continue
      const el = ch
      if (el.id === '__step_presence' || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|IFRAME|svg|SVG)$/.test(el.tagName)) continue
      const cs = getComputedStyle(el)
      if (cs.display === 'none' || cs.visibility === 'hidden') continue
      if (el.matches(INTERACTIVE)) { flush(); if (visible(el)) add(describe(el)); continue }
      if (/^H[1-6]$/.test(el.tagName)) { flush(); const t = words(el); if (t) add(el.tagName.toLowerCase() + ' ' + short(t, 120)); walk(el); run = ''; continue }
      if (el.tagName === 'IMG') { if (el.alt && !mute) run += ' [image: ' + el.alt + '] '; continue }
      // A field's label is already its name on the field's own line; said again it is only noise.
      if (el.tagName === 'LABEL' && el.control) { mute++; walk(el); mute--; continue }
      const block = !cs.display.startsWith('inline') && cs.display !== 'contents'
      if (block) flush()
      walk(el)
      if (block) flush()
    }
  }
  walk(root)
  flush()
  lines.push('scroll: ' + Math.round(window.scrollY) + ' of ' + Math.max(0, document.documentElement.scrollHeight - window.innerHeight) + ' (viewport ' + window.innerWidth + 'x' + window.innerHeight + ')')
  return lines.join('\n')
}
/** Resolves once the page has stopped changing for `idle` ms, or after `cap` ms whatever it does. */
const quiet = (idle, cap) => new Promise((res) => {
  let t = 0
  const done = () => { mo.disconnect(); clearTimeout(t); clearTimeout(c); res() }
  const mo = new MutationObserver((list) => {
    if (list.every((m) => m.target.closest && m.target.closest('#__step_presence'))) return
    clearTimeout(t)
    t = setTimeout(done, idle)
  })
  mo.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true })
  t = setTimeout(done, idle)
  const c = setTimeout(done, cap)
})
