// Ways to move with the page: classes that come and go, a line that follows, a canvas.
const header = document.querySelector('.masthead')
const title = document.querySelector('h1')
const opening = document.querySelector('.opening')
const canvas = document.querySelector('.opening__rings')
const root = document.querySelector('.chapter__root')
const path = root.querySelector('path')
// The width of the window decides how the line runs, whether there is an aside and which picture is shown.
if (innerWidth < 600) {
  path.setAttribute('d', 'M10 10 C 60 10 60 120 290 120')
  document.querySelector('.chapter__aside').remove()
  const small = document.createElement('source')
  small.srcset = "data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20width='60'%20height='40'%3E%3Ccircle%20cx='30'%20cy='20'%20r='15'/%3E%3C/svg%3E"
  document.querySelector('.chapter__leaf').prepend(small)
}
const length = Math.ceil(path.getTotalLength())
path.style.strokeDasharray = `${length}`

const topOf = (element) => element.getBoundingClientRect().top
const share = (n) => Math.min(1, Math.max(0, n))

function rings() {
  const [width, height] = [canvas.clientWidth, canvas.clientHeight]
  if (canvas.width !== width) canvas.width = width
  if (canvas.height !== height) canvas.height = height
  const brush = canvas.getContext('2d')
  brush.clearRect(0, 0, width, height)
  brush.strokeStyle = '#2f6b3a'
  brush.lineWidth = 3
  const grown = share(-topOf(opening) / (opening.offsetHeight - innerHeight))
  for (let ring = 1; ring <= 6; ring++) {
    brush.beginPath()
    brush.arc(width / 2, height / 2, ring * (12 + 40 * grown), 0, 2 * Math.PI)
    brush.stroke()
  }
}

function update() {
  header.classList.toggle('is-scrolled', scrollY > 0)
  title.style.opacity = `${1 - share((scrollY - 100) / 300)}`
  path.style.strokeDashoffset = `${length * (1 - share((innerHeight - topOf(root)) / innerHeight))}`
  for (const element of document.querySelectorAll('.chapter__title, .chapter__list'))
    element.classList.toggle('is-shown', topOf(element) < innerHeight * 0.8)
  // It appears, stays until it is well out of sight again, and fades on its way out at the top.
  const caption = document.querySelector('.chapter__caption')
  const down = topOf(caption) / innerHeight
  if (down < 0.8 || down > 1.2) caption.classList.toggle('is-shown', down < 0.8)
  caption.style.transition = down < 0.4 ? 'none' : ''
  caption.style.opacity = down < 0.4 ? `${share(down / 0.4 - 0.2)}` : ''
  const note = document.querySelector('.chapter__note')
  if (topOf(note) < innerHeight * 0.8) note.classList.add('is-shown')
  // Who has a mouse can point at it instead.
  if (matchMedia('(hover: none)').matches) document.querySelector('.chapter__leaf').style.opacity = topOf(note) < innerHeight ? '1' : '0.5'
  rings()
}
addEventListener('scroll', update, { passive: true })
addEventListener('resize', update)
update()
