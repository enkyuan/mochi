// Everything here is only shown and hidden: with an attribute, with a class, or by the browser.
const one = (id) => document.getElementById(id)

/** A menu or a list that its button opens, and the button, Escape or a click elsewhere closes. */
function opens(button, panel, show) {
  const set = (open) => {
    button.setAttribute('aria-expanded', String(open))
    show(open)
  }
  const isOpen = () => button.getAttribute('aria-expanded') === 'true'
  button.addEventListener('click', () => set(!isOpen()))
  document.addEventListener('keydown', (event) => event.key === 'Escape' && isOpen() && set(false))
  document.addEventListener('pointerdown', (event) => {
    if (isOpen() && !panel.contains(event.target) && !button.contains(event.target)) set(false)
  })
  return () => set(false)
}

const filters = one('filter-menu')
const shutFilters = opens(one('filter'), filters, (open) => { filters.hidden = !open })
for (const item of filters.querySelectorAll('button')) item.addEventListener('click', shutFilters)

const languages = one('languages')
const shutLanguages = opens(one('language'), languages, (open) => languages.classList.toggle('languages--open', open))
for (const option of languages.children)
  option.addEventListener('click', () => {
    for (const other of languages.children) other.setAttribute('aria-selected', String(other === option))
    one('language').textContent = option.textContent
    shutLanguages()
  })

// The way popper libraries do it: an element at the end of the page, moved to its button.
let shared = null
const share = one('share')
const unshare = () => {
  shared?.remove()
  shared = null
  share.setAttribute('aria-expanded', 'false')
}
share.addEventListener('click', () => {
  if (shared) return unshare()
  shared = document.createElement('div')
  shared.setAttribute('data-popper', '')
  shared.innerHTML = '<div class="popper" data-side="bottom" data-align="start"><p>Tell somebody.</p><a href="/pricing">Copy the address</a></div>'
  document.body.append(shared)
  const at = share.getBoundingClientRect()
  Object.assign(shared.style, { position: 'fixed', left: '0px', top: '0px', transform: `translate(${Math.round(at.left)}px, ${Math.round(at.bottom + 8)}px)`, 'min-width': 'max-content' })
  share.setAttribute('aria-expanded', 'true')
})
document.addEventListener('keydown', (event) => event.key === 'Escape' && shared && unshare())

// A window that is transparent while it is shut.
const news = one('news')
const setNews = (open) => {
  news.classList.toggle('news--open', open)
  document.querySelector('.shade').classList.toggle('shade--on', open)
  news.inert = !open
  document.body.style.overflow = open ? 'hidden' : ''
}
one('join').addEventListener('click', () => setNews(true))
one('news-close').addEventListener('click', () => setNews(false))
document.querySelector('.shade').addEventListener('click', () => setNews(false))
document.addEventListener('keydown', (event) => event.key === 'Escape' && setNews(false))

const settings = one('settings-box')
one('settings').addEventListener('click', () => settings.showModal())
one('settings-close').addEventListener('click', () => settings.close())

const term = document.querySelector('.term')
term.addEventListener('mouseenter', () => one('iban').classList.add('bubble--on'))
term.addEventListener('mouseleave', () => one('iban').classList.remove('bubble--on'))
