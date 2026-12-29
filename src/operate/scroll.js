// Runs in a page that is scrolled from its top to its end and back (`src/operate/scroll.rs`), and
// writes down what that does: which elements look different at which place, how long the change
// takes, and what the canvases draw. Installed before the page's own scripts, so that it hears of
// every line a canvas draws, and before `operate.js`, whose node numbers it uses. What the page's
// drawings do by themselves is up to `moving.js`.
(() => {
  if (window.top !== window || window.mochiScroll) return;
  // A page may have a class of its own that goes by one of these names.
  const { Map, Set, WeakMap, Promise, Node, MutationObserver } = window;
  // Or put its own functions in the place of these.
  const scrollTo = window.scrollTo.bind(window);
  const clock = performance.now.bind(performance);
  const { mochiMoving: moving } = window;
  const later = setTimeout.bind(window);
  const paint = requestAnimationFrame.bind(window);
  moving.keepTime();
  const pause = (milliseconds) => new Promise((resolve) => later(resolve, milliseconds));
  /** The next picture, or a moment without one. */
  const picture = () => new Promise((resolve) => (paint(() => later(resolve, 0)), later(resolve, 60)));

  // ----- what a canvas draws ------------------------------------------------------------------

  /** By canvas: the shapes since it was last wiped, and why they do not say what it shows. */
  const drawings = new Map();
  const round = (n) => Math.round(n * 10) / 10;
  const drawingOf = (canvas, kind) => {
    if (!drawings.has(canvas)) drawings.set(canvas, { kind, shapes: [], path: [], by: null, foreign: null });
    return drawings.get(canvas);
  };
  const originalContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
    const context = originalContext.call(this, kind, ...rest);
    if (context) drawingOf(this, String(kind));
    return context;
  };
  const MOST_SHAPES = 4000;
  const { prototype: brush } = CanvasRenderingContext2D;
  const matrixOf = brush.getTransform;
  /** `'12'` is a number here, too. */
  const number = (value) => (typeof value === 'string' && value.trim() && Number.isFinite(Number(value)) ? Number(value) : value);
  /** Such a call does nothing. */
  const isVoid = (args) => args.some((value) => typeof value === 'number' && !Number.isFinite(value));
  /** Hear of a call before the canvas does. */
  const hear = (name, told) => {
    const original = brush[name];
    brush[name] = function (...args) {
      const drawing = drawingOf(this.canvas, '2d');
      try {
        if (!isVoid(args)) told(drawing, this, args.map(number));
      } catch {
        drawing.foreign ??= name;
      }
      return original.apply(this, args);
    };
  };
  const placed = (drawing, context, x, y) => {
    const m = (drawing.by ??= matrixOf.call(context));
    return [m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f];
  };
  const scaleOf = (m) => Math.sqrt(Math.abs(m.a * m.d - m.b * m.c));
  for (const name of ['setTransform', 'resetTransform', 'transform', 'translate', 'scale', 'rotate', 'restore'])
    hear(name, (drawing) => (drawing.by = null));
  // A path is a list of parts: a line through points, or a circle.
  hear('beginPath', (drawing) => (drawing.path = []));
  hear('moveTo', (d, c, [x, y]) => d.path.push({ points: [placed(d, c, x, y)] }));
  const goOn = (d, point) => {
    const last = d.path.at(-1);
    if (last?.points && !last.closed) last.points.push(point);
    else d.path.push({ points: [point] });
  };
  hear('lineTo', (d, c, [x, y]) => goOn(d, placed(d, c, x, y)));
  hear('closePath', (d) => d.path.at(-1)?.points && (d.path.at(-1).closed = true));
  // Curves become the points on them, like everything else that is drawn step by step.
  const curve = (at) => (d, c, args) => {
    const list = [];
    for (let i = 0; i < args.length; i += 2) list.push(placed(d, c, args[i], args[i + 1]));
    const from = d.path.at(-1)?.points?.at(-1) ?? list[0];
    for (let step = 1; step <= 24; step++) goOn(d, at(step / 24, [from, ...list]));
  };
  const mix = (t, [x, y], [u, v]) => [x + (u - x) * t, y + (v - y) * t];
  const along = (t, points) => {
    while (points.length > 1) points = points.slice(1).map((point, i) => mix(t, points[i], point));
    return points[0];
  };
  hear('quadraticCurveTo', curve(along));
  hear('bezierCurveTo', curve(along));
  hear('arc', (d, c, [x, y, r, from, to, back]) => {
    const [cx, cy] = placed(d, c, x, y);
    const radius = r * scaleOf(d.by);
    // One that goes backwards may cut a hole.
    const isRound = Math.abs(to - from) >= 2 * Math.PI - 0.001;
    if (isRound && !back) return void d.path.push({ circle: [cx, cy, radius] });
    let turn = isRound ? -2 * Math.PI : to - from;
    if (back && turn > 0) turn -= 2 * Math.PI;
    if (!back && turn < 0) turn += 2 * Math.PI;
    for (let step = 0; step <= 24; step++) {
      const angle = from + (turn * step) / 24;
      goOn(d, placed(d, c, x + r * Math.cos(angle), y + r * Math.sin(angle)));
    }
  });
  const box = (d, c, [x, y, w, h]) => {
    const corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    return { points: corners.map(([u, v]) => placed(d, c, u, v)), closed: true };
  };
  hear('rect', (d, c, args) => d.path.push(box(d, c, args)));
  const show = (d, c, path, how) => {
    if (d.shapes.length >= MOST_SHAPES) return void (d.foreign ??= 'too much');
    d.by ??= matrixOf.call(c);
    const paintOf = c[how === 'stroke' ? 'strokeStyle' : 'fillStyle'];
    if (typeof paintOf !== 'string') return void (d.foreign ??= 'gradient');
    const shape = { [how]: paintOf, alpha: c.globalAlpha };
    if (how === 'stroke') {
      shape.width = c.lineWidth * scaleOf(d.by);
      if (c.lineCap !== 'butt') shape.cap = c.lineCap;
      if (c.getLineDash().length) d.foreign ??= 'dashes';
    }
    if (c.globalCompositeOperation !== 'source-over' || c.shadowBlur || (c.filter ?? 'none') !== 'none') d.foreign ??= 'compositing';
    d.shapes.push({ ...shape, path: path.map((part) => ({ ...part, points: part.points && [...part.points] })) });
  };
  for (const how of ['stroke', 'fill'])
    hear(how, (d, c, [other]) => {
      if (other instanceof Path2D) d.foreign ??= 'path';
      else if (other === 'evenodd') d.foreign ??= other;
      else if (d.path.length) show(d, c, d.path, how);
    });
  const wipes = (d, c, [x, y, w, h]) => {
    const [[left, top], , [right, bottom]] = box(d, c, [x, y, w, h]).points;
    return left <= 1 && top <= 1 && right >= c.canvas.width - 1 && bottom >= c.canvas.height - 1;
  };
  const wiped = (d) => {
    d.shapes = [];
    d.foreign = null;
  };
  hear('clearRect', (d, c, args) => (wipes(d, c, args) ? wiped(d) : (d.foreign ??= 'clearRect')));
  hear('fillRect', (d, c, args) => {
    if (wipes(d, c, args)) {
      if (c.globalAlpha === 1 && /^#/.test(c.fillStyle)) wiped(d);
      // What was there before shows through, a little less every time.
      else if (d.shapes.length) d.foreign ??= 'fading';
    }
    show(d, c, [box(d, c, args)], 'fill');
  });
  hear('strokeRect', (d, c, args) => show(d, c, [box(d, c, args)], 'stroke'));
  for (const name of ['drawImage', 'putImageData', 'fillText', 'strokeText', 'clip', 'ellipse', 'arcTo', 'roundRect'])
    if (brush[name]) hear(name, (d) => (d.foreign ??= name));
  // A canvas that gets a size is empty.
  const emptied = (canvas) => {
    const drawing = drawings.get(canvas);
    if (drawing) Object.assign(drawing, { shapes: [], path: [], by: null, foreign: null });
  };
  if (brush.reset) hear('reset', (_, c) => emptied(c.canvas));
  const { prototype: canvasOf } = HTMLCanvasElement;
  for (const name of ['width', 'height']) {
    const { get, set } = Object.getOwnPropertyDescriptor(canvasOf, name);
    Object.defineProperty(canvasOf, name, {
      configurable: true,
      enumerable: true,
      get,
      set(value) {
        emptied(this);
        set.call(this, value);
      },
    });
  }
  const { setAttribute } = Element.prototype;
  canvasOf.setAttribute = function (name, value) {
    if (/^(width|height)$/i.test(name)) emptied(this);
    setAttribute.call(this, name, value);
  };
  // Another one draws in its place, perhaps in a worker.
  const { transferControlToOffscreen } = canvasOf;
  if (transferControlToOffscreen)
    canvasOf.transferControlToOffscreen = function () {
      const other = transferControlToOffscreen.call(this);
      drawingOf(this, 'offscreen');
      return other;
    };
  // Sliders and the like go on after a while. How long the longest of them waits.
  let waits = 0;
  for (const name of ['setTimeout', 'setInterval']) {
    const original = window[name];
    window[name] = function (what, milliseconds, ...rest) {
      if (milliseconds >= 1000 && milliseconds <= 10_000) waits = Math.max(waits, milliseconds);
      return original.call(window, what, milliseconds, ...rest);
    };
  }
  // Without a graphics card a scene takes all the time there is, so it stops after a while.
  const DRAWING = 3000;
  /** The page has left its top: a picture shows how a canvas was there. */
  let hasLeft = false;
  let holds = false;
  for (const { prototype } of [window.WebGLRenderingContext, window.WebGL2RenderingContext].filter(Boolean))
    for (const name of Object.getOwnPropertyNames(prototype)) {
      if (!/^(draw(Arrays|Elements|RangeElements)|clear$|clearBuffer|blitFramebuffer)/.test(name)) continue;
      const original = prototype[name];
      if (typeof original !== 'function') continue;
      prototype[name] = function (...args) {
        const drawing = drawingOf(this.canvas, 'webgl');
        if (name.startsWith('draw')) drawing.since ??= clock();
        if (holds || (drawing.since && clock() - drawing.since > DRAWING)) return;
        drawing.drew = true;
        original.apply(this, args);
        // What was drawn is gone after the picture, unless it is taken in the same one.
        if (!drawing.taking && !(hasLeft && drawing.copy)) {
          drawing.taking = true;
          queueMicrotask(() => {
            drawing.taking = false;
            take(this.canvas, drawing);
          });
        }
      };
    }
  let taken = 0;
  function take(canvas, drawing) {
    if (clock() - (drawing.at ?? -1000) < 700 || taken > 40 || !canvas.width || !canvas.height) return;
    drawing.at = clock();
    taken++;
    const copy = (drawing.copy ??= document.createElement('canvas'));
    const scale = Math.min(1, 1600 / Math.max(canvas.width, canvas.height, 1));
    copy.width = Math.max(1, Math.round(canvas.width * scale));
    copy.height = Math.max(1, Math.round(canvas.height * scale));
    originalContext.call(copy, '2d').drawImage(canvas, 0, 0, copy.width, copy.height);
  }

  // ----- how elements look --------------------------------------------------------------------

  /** Properties that change nothing around the element. */
  const LOOKS = [
    'opacity', 'visibility', 'transform', 'translate', 'scale', 'rotate', 'clip-path', 'filter', 'backdrop-filter',
    'background-color', 'background-image', 'background-size', 'background-position', 'color', 'border-top-color', 'border-right-color', 'border-bottom-color', 'border-left-color',
    'box-shadow', 'stroke-dashoffset', 'stroke-dasharray', 'stroke', 'fill', 'stroke-opacity', 'fill-opacity',
    'cx', 'cy', 'r', 'd',
  ];
  /** Properties that do. Their computed values, `auto` among them, and not what comes of them. */
  const LAYOUT = [
    'display', 'position', 'width', 'height', 'max-height', 'max-width', 'min-height', 'top', 'right', 'bottom', 'left',
    'padding-top', 'padding-right', 'padding-bottom', 'padding-left', 'margin-top', 'margin-bottom', 'border-radius',
    'border-top-width', 'border-right-width', 'border-bottom-width', 'border-left-width',
    'font-size', 'column-gap', 'row-gap',
  ];
  const INHERITED = new Set(['visibility', 'color', 'stroke-dashoffset', 'stroke-dasharray', 'stroke', 'fill', 'stroke-opacity', 'fill-opacity', 'font-size']);
  // A `transform` that does nothing still sets a text at other fractions of a pixel.
  const NONE = /^(1|0px)$/;
  const plain = (name, value) => (/^(translate|scale)$/.test(name) && NONE.test(value) ? 'none' : value);

  let elements = [];
  let places = new Map();
  /** By element: how it looks now, and the values each property had, with where that was. */
  let now = [];
  const tracks = new Map();
  const restless = new Set();
  const derived = new Set();
  const nameOf = (i, name) => `${i} ${name}`;
  /** The properties that an animation changes. */
  const namesOf = (effect) =>
    [...new Set(effect.getKeyframes().flatMap(Object.keys))].map((name) => name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`));

  const lookOf = (element) => {
    const style = getComputedStyle(element);
    return LOOKS.map((name) => plain(name, style.getPropertyValue(name)));
  };
  const layoutOf = (element) => {
    const out = {};
    const map = element.computedStyleMap();
    for (const name of LAYOUT) out[name] = String(map.get(name) ?? '');
    return out;
  };
  const customOf = (element) => {
    const out = {};
    for (const name of element.style ?? []) if (name.startsWith('--')) out[name] = element.style.getPropertyValue(name).trim();
    return out;
  };
  const touched = new Set();
  const STATES = new Set(['class', 'id', 'hidden', 'open', 'disabled']);
  /** Look at every element next time, not only at those that something was done to. */
  let everywhere = true;
  let looks = 0;
  /** What was animated at the last look: it may have come to its end since. */
  let animated = new Set();
  /** What an animation keeps as it is when it is over. */
  const kept = new Set();
  const over = new WeakSet();
  const watched = () => {
    const out = new Set();
    for (const animation of document.getAnimations()) {
      const { effect, playState } = animation;
      const at = places.get(effect?.target);
      if (at === undefined || effect.pseudoElement || playState === 'idle') continue;
      out.add(at);
      if (playState !== 'finished' || over.has(animation)) continue;
      over.add(animation);
      for (const name of namesOf(effect)) kept.add(nameOf(at, name));
    }
    const all = new Set([...touched, ...animated, ...out]);
    animated = out;
    return all;
  };
  const heard = (records) => {
    for (const { target, attributeName } of records) {
      const at = places.get(target);
      if (at === undefined) continue;
      touched.add(at);
      // What a class changes, it may change anywhere; a style or the shape of a drawing is its own.
      if (!STATES.has(attributeName) && !/^(data|aria)-/.test(attributeName)) continue;
      everywhere = true;
      for (const below of [...target.querySelectorAll('*')].slice(0, 5000)) if (places.has(below)) touched.add(places.get(below));
    }
  };
  const observer = new MutationObserver(heard);
  const observe = () => observer.observe(document, { subtree: true, attributes: true });

  /** What is different since the last look: `[element, property, before, after]`. */
  function differences() {
    heard(observer.takeRecords());
    const out = [];
    const all = everywhere || ++looks % 20 === 0;
    everywhere = false;
    const changing = watched();
    for (const i of all ? elements.keys() : changing) {
      // What was taken away has no look.
      if (!elements[i].isConnected) continue;
      const [was, is] = [now[i], lookOf(elements[i])];
      LOOKS.forEach((name, at) => {
        if (is[at] !== was.looks[at] && !restless.has(nameOf(i, name))) out.push([i, name, was.looks[at], is[at]]);
      });
      was.looks = is;
    }
    for (const i of changing) {
      if (!elements[i].isConnected) continue;
      const was = now[i];
      const [layout, custom] = [layoutOf(elements[i]), customOf(elements[i])];
      for (const [old, is] of [[was.layout, layout], [was.custom, custom]])
        for (const name of new Set([...Object.keys(old), ...Object.keys(is)]))
          if (old[name] !== is[name] && !restless.has(nameOf(i, name))) out.push([i, name, old[name] ?? '', is[name] ?? '']);
      Object.assign(was, { layout, custom });
    }
    touched.clear();
    return out;
  }

  const isMoved = (i, name, isKnown = false) => elements[i] instanceof SVGElement && moving.moves(elements[i], name, isKnown);
  const LONGEST = 9000;
  /** By property: at how many places it did not come to rest, and at how many it did. */
  const seen = new Map();
  /** Once may be chance, as when the browser stumbles. */
  const isRestless = ({ moving, resting }) => moving > 1 && resting < 3 * moving;
  /** Is something about to begin or to end, such as a transition with a delay? */
  function isPending(here) {
    for (const { effect, playState, currentTime } of document.getAnimations()) {
      const at = playState === 'running' && places.get(effect?.target);
      const left = effect ? effect.getComputedTiming().endTime - currentTime : 0;
      if (at === undefined || at === false || !(left > 0 && left < 3000)) continue;
      const keys = namesOf(effect).map((name) => nameOf(at, name));
      if (!keys.some((key) => restless.has(key) || here.has(key))) return true;
    }
    return false;
  }
  /** Let the page come to rest where it is. What does not, moves by itself. */
  async function settle(leg, y, end) {
    await rest(leg, y, end);
    if (leg !== 'up') await alive();
  }
  /** The drawings that something goes on moving. */
  const moves = new Map();
  /** Write one down at once: later the page may have thrown away the shapes that it added. */
  function keepMoving({ drawing, y, loop, shapes, moved }) {
    const idOf = (element) => now[places.get(element)]?.id ?? null;
    const parts = (loop ?? []).map(({ shape, names, from, every, frames }) => {
      const node = idOf(shape);
      // A shape that the page added has no place in the snapshot, but the one around it may.
      const around = idOf(shape.parentElement);
      const own = node === null && around !== null ? { inside: around, tag: shape.localName, look: madeOf(shape, names) } : null;
      return { node, own, names, from: Math.round(from), every, frames };
    });
    moves.set(drawing, { node: idOf(drawing), y, parts });
    // What goes on moving is not set by scrolling as well.
    const names = new Set([...moved, ...(loop ?? []).flatMap((part) => part.names.map((name) => name.replace('style ', '')))]);
    for (const shape of new Set([...shapes.keys(), ...(loop ?? []).map(({ shape }) => shape)]))
      for (const name of names) if (places.has(shape)) restless.add(nameOf(places.get(shape), name));
  }
  const PAINT = ['fill', 'fill-opacity', 'stroke', 'stroke-width', 'stroke-opacity', 'stroke-linecap', 'opacity', 'r'];
  /** The attributes that make a shape look as it does, without those that are moved. */
  function madeOf(shape, names) {
    const out = {};
    for (const { name, value } of shape.attributes) if (!/^(class|style|id|data-|on)/.test(name) && !names.includes(name)) out[name] = value;
    const style = getComputedStyle(shape);
    for (const name of PAINT) if (!names.some((moved) => moved.replace('style ', '') === name)) out[name] = style.getPropertyValue(name);
    return out;
  }
  /** Custom properties of which it is known what follows from them. */
  const followed = new Set();
  /** Look at what goes on moving until it is known how that repeats. It is no effect of scrolling. */
  async function alive() {
    await moving.done((shape) => places.has(shape));
    for (const answer of moving.answers()) if (!moves.has(answer.drawing)) keepMoving(answer);
    for (const [shape, name, values] of moving.written()) {
      const i = places.get(shape);
      if (i === undefined || followed.has(nameOf(i, name))) continue;
      followed.add(nameOf(i, name));
      restless.add(nameOf(i, name));
      // What follows from a custom property that is written goes on as well.
      const [before, transition] = [name, 'transition'].map((one) => shape.style.getPropertyValue(one));
      shape.style.setProperty('transition', 'none', 'important');
      const looks = values.map((value) => (shape.style.setProperty(name, value), lookOf(shape)));
      shape.style.setProperty(name, before);
      shape.style.setProperty('transition', transition);
      LOOKS.forEach((look, at) => {
        if (new Set(looks.map((one) => one[at])).size > 1) restless.add(nameOf(i, look));
      });
    }
  }
  async function rest(leg, y, end) {
    const start = clock();
    const here = new Set();
    const changes = new Map();
    let still = 0;
    while (still < 2) {
      await (still ? pause(35) : picture());
      const found = differences().filter(([i, name]) => !here.has(nameOf(i, name)) && !isMoved(i, name));
      const time = clock() - start;
      for (const [i, name, before, after] of found) {
        const key = nameOf(i, name);
        const change = changes.get(key) ?? { i, name, before, from: time, seen: new Map([[before, 1]]), turns: 0 };
        // It has been here before: it goes round and round.
        if (change.seen.has(after) && after !== before) change.turns++;
        change.seen.set(after, 1);
        Object.assign(change, { after, to: time });
        changes.set(key, change);
        if (change.turns > 2) here.add(key);
      }
      still = found.length || (time < 4000 && isPending(here)) ? 0 : still + 1;
      if (!still) await pause(25);
      if (time > LONGEST || clock() > end) {
        for (const [key, change] of changes) if (time - change.to < 300) here.add(key);
        break;
      }
    }
    for (const [key, { i, name, before, after, from, to }] of changes) {
      if (isMoved(i, name, true)) restless.add(key);
      else if (isMoved(i, name)) here.add(key);
      const times = seen.get(key) ?? { moving: 0, resting: 0 };
      seen.set(key, times);
      times[here.has(key) ? 'moving' : 'resting']++;
      if (here.has(key) && (leg === 'first' || isRestless(times))) restless.add(key);
      if (leg === 'first' || restless.has(key) || before === after) continue;
      if (!tracks.has(key)) tracks.set(key, { i, name, down: [[0, before]], up: [], times: [] });
      const track = tracks.get(key);
      track[leg].push([y, after]);
      track.times.push([Math.round(from), Math.round(to - from)]);
    }
  }

  /** Which looks only follow from a custom property that a script writes on an element around them. */
  const asked = new Map();
  function follow(y) {
    const fresh = [...tracks.values()].filter(({ down }) => down.at(-1)[0] === y);
    const causes = fresh.filter(({ name }) => name.startsWith('--'));
    if (!causes.length) return;
    const others = fresh.filter(({ i, name }) => {
      const key = nameOf(i, name);
      const times = asked.get(key) ?? 0;
      asked.set(key, times + 1);
      return !name.startsWith('--') && !derived.has(key) && times < 3;
    });
    if (!others.length) return;
    const still = new CSSStyleSheet();
    still.replaceSync('*, ::before, ::after { transition: none !important }');
    const sheets = [...document.adoptedStyleSheets];
    document.adoptedStyleSheets = [...sheets, still];
    const read = ({ i, name }) =>
      LOOKS.includes(name) ? plain(name, getComputedStyle(elements[i]).getPropertyValue(name)) : String(elements[i].computedStyleMap().get(name) ?? '');
    const before = others.map(read);
    for (const { i, name, down } of causes) elements[i].style.setProperty(name, down[0][1]);
    others.forEach((track, at) => {
      if (read(track) !== before[at]) derived.add(nameOf(track.i, track.name));
    });
    for (const { i, name, down } of causes) elements[i].style.setProperty(name, down.at(-1)[1]);
    others.forEach(read);
    document.adoptedStyleSheets = sheets;
  }

  // ----- the frames of the canvases -----------------------------------------------------------

  const canvases = new Map();
  const inSight = (element) => {
    const { top, bottom, width, height } = element.getBoundingClientRect();
    return width > 1 && height > 1 && bottom > 0 && top < innerHeight && element.checkVisibility({ visibilityProperty: true });
  };
  /** The shapes of a canvas in the pixels of the page, or why there are none. */
  function frameOf(canvas, drawing) {
    if (drawing.kind !== '2d' || drawing.foreign) return null;
    const [x, y] = [canvas.clientWidth / canvas.width, canvas.clientHeight / canvas.height];
    return drawing.shapes.map(({ path, width, ...shape }) => ({
      ...shape,
      ...(width === undefined ? {} : { width: width * x }),
      path: path.map(({ points, circle, closed }) =>
        circle ? { circle: [circle[0] * x, circle[1] * y, circle[2] * x] } : { points: points.map(([a, b]) => [a * x, b * y]), closed },
      ),
    }));
  }
  const written = (frame, to = round) => JSON.stringify(frame, (_, value) => (typeof value === 'number' ? to(value) : value));
  /** Thin lines look different a tenth of a pixel further. */
  const fine = (n) => Math.round(n * 100) / 100;
  /** The shapes of a frame that are in another one as well. */
  const common = (frame, other) => {
    const there = new Map();
    for (const shape of other) there.set(written(shape), (there.get(written(shape)) ?? 0) + 1);
    return frame.filter((shape) => {
      const key = written(shape);
      const left = there.get(key) ?? 0;
      there.set(key, left - 1);
      return left > 0;
    });
  };
  /**
   * What the canvases in sight show here. Some shapes on them may move by themselves, such as dots
   * that run along lines: what stands still is written down. Where everything moves, it is what was
   * there first.
   */
  async function drawn(y, patience) {
    for (const [canvas, drawing] of drawings) {
      if (!places.has(canvas) || !inSight(canvas)) continue;
      const known = canvases.get(canvas) ?? { frames: [], alive: 0, foreign: null };
      canvases.set(canvas, known);
      let frame = frameOf(canvas, drawing);
      if (!frame) {
        known.foreign = drawing.kind === '2d' ? drawing.foreign : drawing.kind;
        if (!/^webgl/.test(drawing.kind) && !drawing.copy) take(canvas, drawing);
        continue;
      }
      if (!frame.length || known.alive > 2 || known.frames.at(-1)?.text === written(frame)) continue;
      const end = clock() + patience;
      let still = [];
      do {
        await pause(110);
        const again = frameOf(canvas, drawing) ?? [];
        still = common(again, frame);
        frame = again;
      } while (still.length < 0.9 * frame.length && clock() < end);
      const alive = still.length < 0.5 * frame.length;
      known.alive = alive ? known.alive + 1 : 0;
      if (alive && known.frames.length) continue;
      const shapes = alive ? frame : still;
      if (shapes.length) known.frames.push({ y, text: written(frame), frame: shapes, alive });
    }
  }

  // ----- the way down and up ------------------------------------------------------------------

  const furthest = () => Math.max(0, document.documentElement.scrollHeight - innerHeight);
  const go = (y) => scrollTo({ top: y, behavior: 'instant' });

  /**
   * What goes on after a while although nobody scrolls: the slides of a slider, one after the other.
   * Its other slides will do the same.
   */
  async function idle() {
    const until = clock() + (waits && waits + 700);
    while (clock() < until) {
      await pause(200);
      for (const [i, name] of differences()) {
        restless.add(nameOf(i, name));
        for (const { localName, parentElement } of [elements[i]])
          for (const other of parentElement?.children ?? [])
            if (other.localName === localName && places.has(other)) restless.add(nameOf(places.get(other), name));
      }
    }
  }
  /** Is there something else in the page that is scrolled instead of it? */
  const scrollsInside = () =>
    furthest() < innerHeight / 4 &&
    elements.some((element) => {
      const { clientHeight, clientWidth, scrollHeight } = element;
      const isLarge = clientHeight > innerHeight / 2 && clientWidth > innerWidth / 2 && scrollHeight > clientHeight * 1.25;
      return isLarge && element !== document.documentElement && /auto|scroll/.test(getComputedStyle(element).overflowY);
    });

  /** `node`: the number of an element in the snapshot. */
  async function run(numbered, milliseconds) {
    const start = clock();
    // Looking at what goes on moving takes nothing from the time for scrolling.
    const end = () => start + milliseconds + moving.spent();
    for (const [element, id] of numbered) {
      if (element.nodeType !== Node.ELEMENT_NODE || !element.isConnected) continue;
      places.set(element, elements.length);
      elements.push(element);
      now.push({ id, looks: lookOf(element), layout: layoutOf(element), custom: customOf(element) });
    }
    go(0);
    observe();
    await pause(300);
    // What moves although nobody scrolls. An entrance ends, the rest goes on.
    await settle('first', 0, clock() + 6000);
    await pause(500);
    for (const [i, name] of differences()) restless.add(nameOf(i, name));
    await idle();
    await drawn(0, 4000);
    const boxes = elements.map((element) => element.getBoundingClientRect());
    const top = scrollY;
    hasLeft = true;
    let y = 0;
    let isWhole = true;
    // Many headers change as soon as the page is not at its top.
    const first = [2, 12, 28, 50];
    while (true) {
      if (y >= furthest()) {
        // Some pages get longer at their end, and some notice late that they are there.
        if (y) {
          await pause(700);
          await settle('down', y, end());
        }
        if (y >= furthest()) break;
      }
      if (clock() > end()) {
        isWhole = false;
        break;
      }
      y = Math.min(furthest(), first.shift() ?? y + STEP);
      moving.forget();
      go(y);
      await settle('down', y, end());
      follow(y);
      await drawn(y, 700);
    }
    const bottom = y;
    holds = true;
    // On the way back only what changed can change.
    const back = clock() + milliseconds / 3;
    while (y > 0 && clock() < back) {
      y = y <= STEP ? 0 : Math.max(STEP, y - 2 * STEP);
      go(y);
      await settle('up', y, back);
    }
    observer.disconnect();
    return { bottom, isWhole: isWhole && !scrollsInside(), isInside: scrollsInside(), isBack: y <= 0, boxes, top };
  }
  const STEP = 50;

  const parentOf = (i) => places.get(elements[i].parentElement);
  /** Says a child the same as its parent, it has it from there. */
  const isInherited = ({ i, name, down }) => {
    if (!INHERITED.has(name)) return false;
    const above = tracks.get(nameOf(parentOf(i), name));
    if (!above || elements[i].style?.getPropertyValue(name)) return false;
    return JSON.stringify(above.down) === JSON.stringify(down) || above.down.length === down.length && above.down.every(([, value], at) => value === down[at][1]);
  };
  const isOfColour = ({ i, name, down }) => {
    if (!/^(border-.*-color|stroke|fill)$/.test(name)) return false;
    const colour = tracks.get(nameOf(i, 'color'));
    return Boolean(colour) && colour.down.length === down.length && colour.down.every(([, value], at) => value === down[at][1]);
  };

  /** Points of a line without those that lie on it. All frames of a canvas keep the same ones. */
  function needed(lines) {
    const keep = new Set([0, lines[0].length - 1]);
    const split = (from, to) => {
      let [worst, at] = [0.05, -1];
      for (const line of lines) {
        const [[ax, ay], [bx, by]] = [line[from], line[to]];
        const length = Math.hypot(bx - ax, by - ay);
        for (let i = from + 1; i < to; i++) {
          const [px, py] = line[i];
          const off = length < 0.01 ? Math.hypot(px - ax, py - ay) : Math.abs((bx - ax) * (ay - py) - (ax - px) * (by - ay)) / length;
          if (off > worst) [worst, at] = [off, i];
        }
      }
      if (at < 0) return;
      keep.add(at);
      split(from, at);
      split(at, to);
    };
    split(0, lines[0].length - 1);
    return [...keep].sort((a, b) => a - b);
  }
  const alike = (a, b) =>
    a.length === b.length && a.every((shape, s) => shape.path.length === b[s].path.length &&
      shape.path.every((part, p) => part.points?.length === b[s].path[p].points?.length));
  const numbersOf = (frame) => frame.flatMap(({ path }) => path.flatMap(({ points, circle }) => circle ?? points.flat()));

  /** The frames of a canvas, without those that the ones around them already say. */
  function framesOf(frames) {
    const all = frames.map(({ y, frame }) => ({ y, frame }));
    const runs = [];
    for (const one of all) {
      const run = runs.at(-1);
      if (run && alike(run[0].frame, one.frame)) run.push(one);
      else runs.push([one]);
    }
    return runs.flatMap((run) => {
      run[0].frame.forEach((shape, s) =>
        shape.path.forEach((part, p) => {
          if (!part.points || part.points.length < 3) return;
          const keep = needed(run.map(({ frame }) => frame[s].path[p].points));
          for (const { frame } of run) frame[s].path[p].points = keep.map((at) => frame[s].path[p].points[at]);
        }),
      );
      const lists = run.map(({ frame }) => numbersOf(frame));
      const kept = [0];
      for (let from = 0; from < run.length - 1; ) {
        let to = from + 1;
        const fits = (last) => {
          for (let i = from + 1; i < last; i++) {
            const t = (run[i].y - run[from].y) / (run[last].y - run[from].y);
            if (lists[i].some((n, at) => Math.abs(lists[from][at] + (lists[last][at] - lists[from][at]) * t - n) > 0.8)) return false;
          }
          return true;
        };
        while (to + 1 < run.length && fits(to + 1)) to++;
        kept.push(to);
        from = to;
      }
      return kept.map((at) => run[at]);
    });
  }

  function result({ bottom, isWhole, isInside, isBack, boxes, top }) {
    const middle = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)] ?? 0;
    const out = [];
    for (const [key, track] of tracks) {
      if (restless.has(key) || derived.has(key) || isInherited(track) || isOfColour(track)) continue;
      out.push({ node: now[track.i].id, property: track.name, down: track.down, up: track.up,
        delay: middle(track.times.map(([from]) => from)), duration: middle(track.times.map(([, long]) => long)),
        kept: kept.has(key) });
    }
    // Where the elements around them stand while the page is at its top.
    const around = new Map();
    const canvasIds = [...canvases.keys()].map((canvas) => ({ node: now[places.get(canvas)].id }));
    const moved = [...moves.values()];
    for (const { node } of [...out, ...canvasIds, ...moved.filter(({ node }) => node !== null)])
      for (let at = elements.findIndex((_, i) => now[i].id === node); at !== undefined; at = parentOf(at)) {
        if (around.has(at)) break;
        const { y, height } = boxes[at];
        around.set(at, { node: now[at].id, top: round(y + top), height: round(height), position: getComputedStyle(elements[at]).position });
      }
    const pictures = [];
    for (const [canvas, { frames, alive, foreign }] of canvases) {
      const [i, drawing] = [places.get(canvas), drawings.get(canvas)];
      const one = { node: now[i].id, width: round(canvas.clientWidth), height: round(canvas.clientHeight), alive: alive > 0, frames: [], picture: null, why: foreign };
      if (frames.some(({ frame }) => !numbersOf(frame).every(Number.isFinite))) one.why = 'no numbers';
      else if (frames.length) one.frames = JSON.parse(written(framesOf(frames), fine));
      else if (drawing.copy)
        try {
          one.picture = drawing.copy.toDataURL('image/webp', 0.86);
        } catch {
          // The browser gives nobody the pixels of an image from another site.
          one.why = 'image of another site';
        }
      pictures.push(one);
    }
    for (const canvas of drawings.keys())
      if (places.has(canvas) && !canvases.has(canvas))
        pictures.push({ node: now[places.get(canvas)].id, width: 0, height: 0, alive: false, frames: [], picture: null, why: 'never in sight' });
    return { bottom, whole: isWhole, inside: isInside, back: isBack, restless: restless.size, tracks: out, boxes: [...around.values()], canvases: pictures, moving: moved };
  }

  let answer = null;
  window.mochiScroll = {
    start(numbered, milliseconds) {
      answer = run(numbered, milliseconds).then(result);
      answer.catch(() => {});
    },
    /** The answer, or `null` when there is none yet after so many milliseconds. */
    wait: (milliseconds) => Promise.race([answer, pause(milliseconds).then(() => null)]),
  };
})();
