// Every part that a control shows is made here, when it is asked for, as frameworks do.
const all = (selector, root = document) => [...root.querySelectorAll(selector)]
const one = (selector, root = document) => root.querySelector(selector)

/** An element from a tag, its attributes and its children. */
function make(tag, attributes = {}, ...children) {
  const element = document.createElement(tag)
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value)
  element.append(...children)
  return element
}

// Menus in the bar: one panel for all of them, there while the pointer is.
const PANELS = {
  products: [['Cards', '/pricing'], ['Accounts', '/controls/']],
  company: [['About us', '/'], ['Questions', '/pricing/faq/'], ['Prices', '/pricing']],
}
const nav = one('.top__nav')
const panel = one('.top__panel')
const inner = one('.top__inner')
const shut = () => {
  inner.replaceChildren()
  panel.classList.remove('top__panel--open')
  panel.style.height = '0px'
}
for (const button of all('[data-panel]'))
  button.addEventListener('mouseenter', () => {
    const links = PANELS[button.dataset.panel].map(([name, href]) => make('a', { class: 'sub__link', href }, name))
    inner.replaceChildren(make('div', { class: 'sub' }, make('p', { class: 'sub__title' }, button.textContent), ...links))
    panel.classList.add('top__panel--open')
    panel.style.height = `${inner.scrollHeight}px`
  })
one('a.top__link').addEventListener('mouseenter', shut)
nav.addEventListener('mouseleave', shut)

// The drawer of small screens is in the page from the start.
const opener = one('.top__open')
const drawer = one('#drawer')
opener.addEventListener('click', () => {
  const open = opener.getAttribute('aria-expanded') !== 'true'
  opener.setAttribute('aria-expanded', String(open))
  drawer.style.display = open ? '' : 'none'
  document.documentElement.classList.toggle('is-open', open)
  one('main').inert = open
})

/** What a button shows beside itself: closed by the button, by Escape and by a click elsewhere. */
function popup(button, render, { focus = false } = {}) {
  let shown = null
  const close = () => {
    shown?.remove()
    shown = null
    button.setAttribute('aria-expanded', 'false')
    button.parentElement.removeAttribute('data-state')
  }
  const open = () => {
    shown = render(close)
    button.setAttribute('aria-expanded', 'true')
    button.parentElement.setAttribute('data-state', 'open')
    button.after(shown)
  }
  button.addEventListener('click', () => (shown && !focus ? close() : shown || open()))
  document.addEventListener('keydown', (event) => event.key === 'Escape' && shown && close())
  document.addEventListener('pointerdown', (event) => {
    if (shown && !shown.contains(event.target) && event.target !== button && !button.contains(event.target)) close()
  })
  return { close, refresh: () => shown && (shown.replaceWith((shown = render(close))), undefined) }
}

// Sorting.
const sort = one('.sort__button')
const value = one('.sort__value')
popup(sort, (close) =>
  make(
    'ul',
    { class: 'sort__list', role: 'listbox', 'aria-label': 'Sort by' },
    ...['Latest', 'Oldest', 'Title'].map((name) => {
      const option = make('li', { class: 'sort__option', role: 'option', tabindex: '-1', 'aria-selected': String(name === value.textContent) }, name)
      option.addEventListener('click', () => {
        value.textContent = name
        close()
      })
      return option
    }),
  ),
)

/** One of several is on. */
function choose(buttons, attribute, chosen) {
  for (const button of buttons)
    button.addEventListener('click', () => {
      for (const other of buttons) {
        other.setAttribute(attribute, String(other === button))
        other.tabIndex = other === button ? 0 : -1
      }
      chosen(button)
    })
}
choose(all('.view__option'), 'aria-checked', (button) => {
  one('.list').className = `list list--${button.textContent.toLowerCase()}`
})
const file = one('.code__file')
choose(all('.code__tab'), 'aria-selected', (button) => {
  one('.code__panel').setAttribute('aria-labelledby', button.id)
  file.textContent = button.id === 'vue' ? "'./Button.vue'" : "'./Button.jsx'"
})

// Copying says so for a while.
const copy = one('.copy')
copy.addEventListener('click', async () => {
  await navigator.clipboard?.writeText(one('.code__panel code').textContent)
  const say = (done) => {
    copy.title = done ? 'Copied!' : 'Copy to clipboard'
    one('.copied').dataset.visible = String(done)
    one('.copied').setAttribute('aria-hidden', String(!done))
  }
  say(true)
  setTimeout(say, 1500, false)
})

const menu = (names) => (close) =>
  make(
    'div',
    { class: 'menu', role: 'menu' },
    ...names.map((name) => {
      if (name === '-') return make('div', { class: 'menu__line', role: 'separator' })
      const item = make('button', { type: 'button', class: 'menu__item', role: 'menuitem' }, name)
      item.addEventListener('click', close)
      return item
    }),
  )
popup(one('[data-shows=menu]'), menu(['Rename', 'Duplicate', '-', 'Archive']))
popup(one('[data-shows=file]'), menu(['New', 'Open', '-', 'Print']))
popup(one('[data-shows=edit]'), menu(['Undo', 'Redo']))
popup(one('[data-shows=popover]'), () =>
  make('div', { class: 'popover' }, make('p', {}, 'A page made for tests.'), make('a', { href: '/controls/' }, 'More controls')),
)

// A tooltip takes a moment.
const help = one('.help')
let timer
help.addEventListener('mouseenter', () => {
  timer = setTimeout(() => {
    help.setAttribute('aria-describedby', 'help-tip')
    help.after(make('div', { class: 'tip', role: 'tooltip', id: 'help-tip' }, 'Ask us anything'))
  }, 300)
})
help.addEventListener('mouseleave', () => {
  clearTimeout(timer)
  one('#help-tip')?.remove()
  help.removeAttribute('aria-describedby')
})

/** A window over the page, at the end of the body. */
function dialog(button, role, title, text, buttons) {
  button.addEventListener('click', () => {
    const cover = make('div', { class: 'cover' })
    const names = { role, 'aria-modal': 'true', 'aria-labelledby': `${role}-title`, 'aria-describedby': `${role}-text` }
    const box = make('div', { class: 'dialog', ...names }, make('h2', { id: `${role}-title` }, title), make('p', { id: `${role}-text` }, text))
    const close = () => {
      cover.remove()
      box.remove()
      document.removeEventListener('keydown', leave)
    }
    const leave = (event) => event.key === 'Escape' && close()
    for (const name of buttons) {
      const action = make('button', { type: 'button', class: 'plain' }, name)
      action.addEventListener('click', close)
      box.append(action)
    }
    if (role === 'dialog') cover.addEventListener('click', close)
    document.addEventListener('keydown', leave)
    document.body.append(cover, box)
  })
}
dialog(one('[data-shows=dialog]'), 'dialog', 'Your profile', 'Change how others see you.', ['Close'])
dialog(one('[data-shows=alert]'), 'alertdialog', 'Delete the account?', 'Nothing of it can be brought back.', ['Cancel', 'Delete'])

// The countries that contain what was typed.
const country = one('#country')
const countries = popup(
  country,
  (close) =>
    make(
      'ul',
      { class: 'sort__list', role: 'listbox', 'aria-label': 'Countries' },
      ...['Austria', 'Belgium', 'Chile'].filter((name) => name.toLowerCase().includes(country.value.toLowerCase())).map((name) => {
        const option = make('li', { class: 'sort__option', role: 'option', 'aria-selected': String(country.value === name) }, name)
        option.addEventListener('click', () => {
          country.value = name
          close()
        })
        return option
      }),
    ),
  { focus: true },
)
country.addEventListener('input', countries.refresh)

const tick = one('.tick')
tick.addEventListener('click', () => tick.setAttribute('aria-checked', String(tick.getAttribute('aria-checked') !== 'true')))
