// Scroll behaviours of the scroll fixture pages (written for the test suite):
//   .once      an IntersectionObserver adds `is-in` once (a once-only class reveal)
//   .rev       `is-on` follows the scroll position: on once the element is above the middle of
//              the viewport (reversible, with a CSS animation)
//   .band      `in-view` while the element intersects the viewport (on, then off again)
//   .inline    a scroll listener sets an inline opacity once the element enters the viewport
//   x-reveal   a custom element that gets an `in-view` attribute once; its child fades in
//   .waapi     an Element.animate fade, once (no class, attribute or style write)
// With <body data-smooth>, a wheel-driven smooth scroller cancels native wheel scrolling and eases
// the position in a self-rescheduling animation-frame loop (the loop shape of the Lenis README).
const once = new IntersectionObserver((entries) => {
  for (const e of entries) {
    if (!e.isIntersecting) continue;
    once.unobserve(e.target);
    if (e.target.localName === 'x-reveal') e.target.setAttribute('in-view', '');
    else if (e.target.classList.contains('waapi')) e.target.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 200, fill: 'forwards' });
    else e.target.classList.add('is-in');
  }
});
document.querySelectorAll('.once, x-reveal, .waapi').forEach((el) => once.observe(el));
const band = new IntersectionObserver((entries) => {
  for (const e of entries) e.target.classList.toggle('in-view', e.isIntersecting);
});
document.querySelectorAll('.band').forEach((el) => band.observe(el));
const onScroll = () => {
  for (const el of document.querySelectorAll('.rev')) el.classList.toggle('is-on', scrollY + innerHeight / 2 > el.offsetTop);
  for (const el of document.querySelectorAll('.inline')) if (scrollY + innerHeight > el.offsetTop) el.style.opacity = '1';
};
addEventListener('scroll', onScroll, { passive: true });
onScroll();
// With ?probe, a request to another origin (this server under its other loopback name), which a
// collector fenced to the capture's origins must block; with ?probe=<origin>, one to that origin
// as well (the capture's live origin, which a replay must not load).
const probe = new URLSearchParams(location.search).get('probe');
if (probe !== null) {
  const other = location.hostname === 'localhost' ? '127.0.0.1' : 'localhost';
  for (const origin of [`${location.protocol}//${other}:${location.port}`, probe].filter(Boolean)) fetch(`${origin}/scroll/reveal.css`).catch(() => {});
}
if (document.body.hasAttribute('data-smooth')) {
  let target = 0;
  let current = 0;
  const limit = () => document.documentElement.scrollHeight - innerHeight;
  addEventListener('wheel', (e) => { e.preventDefault(); target = Math.max(0, Math.min(limit(), target + e.deltaY)); }, { passive: false });
  const frame = () => {
    current += (target - current) * 0.2;
    if (Math.abs(target - current) < 0.5) current = target;
    window.scrollTo(0, current);
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}
