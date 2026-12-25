// The script says which part is open, chosen or pressed; every look is in controls.css.
const all = (selector) => [...document.querySelectorAll(selector)]

const menu = document.querySelector('.bar__menu')
const menuButton = document.querySelector('.bar__button')
menuButton.addEventListener('click', () => {
  menuButton.setAttribute('aria-expanded', String(menu.toggleAttribute('data-open')))
})

/** Buttons that choose one of several parts: the button and its part share a place in the page. */
function choose(buttons, parts, attribute, active) {
  buttons.forEach((button, chosen) =>
    button.addEventListener('click', () => {
      buttons.forEach((other, i) => {
        other.setAttribute(attribute, String(i === chosen))
        other.classList.toggle(active.button, i === chosen)
        parts[i].classList.toggle(active.part, i === chosen)
        parts[i].setAttribute('aria-hidden', String(i !== chosen))
      })
    }),
  )
}
choose(all('.flow'), all('.flows__graphic'), 'aria-pressed', {
  button: 'flow--active',
  part: 'flows__graphic--active',
})
choose(all('.install__tab'), all('.command'), 'aria-selected', {
  button: 'install__tab--selected',
  part: 'command--active',
})

for (const question of all('.answer__question'))
  question.addEventListener('click', () => {
    for (const answer of all('.answer')) {
      const own = answer.contains(question)
      const open = own && !answer.hasAttribute('data-open')
      answer.toggleAttribute('data-open', open)
      answer.querySelector('.answer__question').setAttribute('aria-expanded', String(open))
    }
  })

const mode = document.querySelector('.switch')
mode.addEventListener('click', () => {
  mode.setAttribute('aria-checked', String(mode.getAttribute('aria-checked') !== 'true'))
})
