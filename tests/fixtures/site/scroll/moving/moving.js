// Drawings that a script goes on moving once they are in sight.
const shape = (into, name, attributes) => {
  const element = document.createElementNS('http://www.w3.org/2000/svg', name);
  for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, value);
  return into.appendChild(element);
};
const inSight = (element, start) => {
  const seen = new IntersectionObserver(([{ isIntersecting }]) => isIntersecting && (seen.disconnect(), start(performance.now())), { threshold: 0.5 });
  seen.observe(element);
};

// Eight rays, of which the ones behind are not seen. A turn takes 16 seconds, so after two of them
// it looks the same again.
const rays = document.querySelector('.rays');
const all = Array.from({ length: 8 }, (_, i) => ({
  angle: (i / 8) * 2 * Math.PI,
  line: shape(rays, 'path', { class: 'ray' }),
  tip: shape(rays, 'circle', { class: 'tip', r: 3 }),
  x: 0,
  shown: 0,
}));
const turn = (by) => {
  for (const ray of all) {
    const front = Math.cos(ray.angle + by);
    ray.x = 150 * Math.sin(ray.angle + by);
    ray.shown = Math.max(0, Math.min(1, front * 4));
    ray.line.setAttribute('d', `M 150 20 C ${(150 + ray.x / 2).toFixed(2)} 20, ${(150 + ray.x).toFixed(2)} 100, ${(150 + ray.x).toFixed(2)} 280`);
    ray.tip.setAttribute('cx', (150 + ray.x).toFixed(2));
    ray.tip.setAttribute('cy', 280);
    ray.line.style.strokeOpacity = String(ray.shown);
    ray.tip.style.opacity = String(ray.shown);
  }
};
turn(0);
inSight(rays, (start) => {
  const dots = all.map((ray, i) => ({ ray, dot: shape(rays, 'circle', { class: 'runner', r: 2, style: 'opacity: 0' }), offset: ((i * 0.618) % 1) * 1000 }));
  const step = (time) => {
    turn(((time - start) / 16000) * 2 * Math.PI);
    for (const { ray, dot, offset } of dots) {
      const at = time - start - offset;
      const share = (at % 2500) / 2000;
      const isShown = at > 0 && share < 1;
      if (isShown) {
        const [a, b] = [1 - share, share];
        dot.setAttribute('cx', (150 + ray.x * (3 * a * a * b * 0.5 + 3 * a * b * b + b ** 3)).toFixed(2));
        dot.setAttribute('cy', (20 * a ** 3 + 60 * a * a * b + 300 * a * b * b + 280 * b ** 3).toFixed(2));
      }
      dot.style.opacity = isShown ? String(Math.min(1, share * 10, (1 - share) * 10) * ray.shown) : '0';
    }
    requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
});

// Each dot takes as long as its line does.
const lines = document.querySelector('.lines');
inSight(lines, (start) => {
  const dots = [[60, 260], [200, 140]].map(([y, length]) => ({ length, dot: shape(lines, 'circle', { class: 'runner', cy: y, r: 3, style: 'opacity: 0' }) }));
  const step = (time) => {
    for (const { length, dot } of dots) {
      const at = (time - start) % (length * 10 + 600);
      dot.style.opacity = at < length * 10 ? '1' : '0';
      if (at < length * 10) dot.setAttribute('cx', (20 + at / 10).toFixed(2));
    }
    requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
});

const wanders = document.querySelector('.wanders circle');
inSight(wanders.parentElement, (start) => {
  const step = (time) => {
    const t = (time - start) / 1000;
    wanders.setAttribute('cx', (150 + 60 * Math.sin(t) + 60 * Math.sin(t * 1.618)).toFixed(2));
    wanders.setAttribute('cy', (150 + 60 * Math.cos(t * 1.41) + 60 * Math.sin(t * 0.577)).toFixed(2));
    requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
});
