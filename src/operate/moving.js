// Runs in a page that is scrolled (`src/operate/scroll.js`), and writes down what a script of the
// page goes on moving in its drawings (`<svg>`) although nobody scrolls: rays that turn, dots that
// run along lines. From what it sees it finds how that repeats, so that a part of it can be played
// over and over without a jump.
(() => {
  if (window.top !== window || window.mochiMoving) return;
  // A page may have a class of its own that goes by one of these names.
  const { Map, Set, WeakSet, Promise, MutationObserver, SVGElement } = window;
  const clock = performance.now.bind(performance);
  const later = setTimeout.bind(window);
  const paint = requestAnimationFrame.bind(window);
  const pause = (milliseconds) => new Promise((resolve) => later(resolve, milliseconds));

  /** What says where a shape is. Its style says the rest. */
  const GEOMETRY = ['d', 'points', 'cx', 'cy', 'r', 'rx', 'ry', 'x', 'y', 'x1', 'y1', 'x2', 'y2', 'width', 'height', 'transform'];
  /** Milliseconds between two looks at a shape that moves. */
  const STEP = 40;
  /** In this time every shape is drawn once. */
  const FIRST = 3 * STEP;
  /** So long without a change, and it has come to rest. */
  const REST = 250;
  /** What moves for so long goes on by itself. */
  const SURE = 1200;
  /** So long an entrance may take, which comes to rest. */
  const ENTRANCE = 5000;
  /** The longest that one drawing is looked at, and all those of a page. */
  const LONGEST = 24_000;
  const ALL = 100_000;
  const MOST_SHAPES = 400;
  const NUMBER = /-?\d*\.?\d+(?:e[-+]?\d+)?/gi;

  // ----- the time of the page -------------------------------------------------------------------

  /**
   * The longest that a frame counts while a drawing moves. Looking at it takes time, and a script
   * that is told of a long frame leaves some of it out or jumps, which it does for no visitor.
   */
  const FRAME = 50;
  /** How far the time of the page is behind, and its latest frame: by the real time and by its own. */
  let [behind, real, own] = [0, clock(), clock()];
  /** When scripts were told of that frame, which on a busy page is a while after it began. */
  let since = clock();
  /** The latest time that a script of the page was told, and how often one asked since that frame. */
  let [told, asked] = [0, 0];
  /** What asks so often in one frame waits for the time to pass, and would wait for ever. */
  const PATIENCE = 100_000;
  const isMoving = () => [...runs.values()].some((run) => own - run.last < REST);
  /** The time of the page. */
  function present() {
    const passed = clock() - since;
    return (told = Math.max(told, own + (passed > FRAME && ++asked < PATIENCE && isMoving() ? FRAME : passed)));
  }
  /** What scripts are told in the frame that began at `time`. */
  function frameAt(time) {
    if (time <= real) return own;
    if (isMoving()) behind = Math.max(behind, time - own - FRAME);
    // Who has waited is told so.
    [real, own, since] = [time, Math.max(own, time - behind, asked < PATIENCE ? 0 : told), clock()];
    asked = 0;
    if (toCome && !--toCome) scrolled = own;
    return own;
  }
  /** Gives the page its own time. Only what asked for the functions before goes on by the real one. */
  function keepTime() {
    const tick = (time) => (frameAt(time), paint(tick));
    paint(tick);
    const realDate = Date.now.bind(Date);
    performance.now = present;
    Date.now = () => Math.floor(realDate() - clock() + present());
    window.requestAnimationFrame = (callback) => paint((time) => callback(frameAt(time)));
  }

  // ----- looking ------------------------------------------------------------------------------

  /** By drawing: what moves in it since when, and the place of the page where that began. */
  const runs = new Map();
  /** Drawings that were looked at. */
  const known = new WeakSet();
  let spent = 0;
  /**
   * The second frame since the page was scrolled for the last time, and how many are to come until
   * then. A script that waits until something is in sight is told after the first. While somebody
   * scrolls, that is the frame in which others hear of the scrolling.
   */
  let [scrolled, toCome] = [0, 0];
  /** After how long the drawings repeat that were looked at, by when they began. */
  const periods = new Map();

  const outermost = (element) => {
    let out = null;
    for (let at = element.closest('svg'); at; at = at.parentElement?.closest('svg')) out = at;
    return out;
  };
  /** How much is seen of a shape: 0 for nothing. */
  const seenOf = (style) => {
    if (style.display === 'none' || style.visibility !== 'visible') return 0;
    const paint = (kind) => (style[kind] === 'none' ? 0 : Number(style[`${kind}Opacity`]));
    return Number(style.opacity) * Math.max(paint('fill'), paint('stroke'));
  };
  const stateOf = (shape) => {
    const out = {};
    for (const name of GEOMETRY) if (shape.hasAttribute(name)) out[name] = shape.getAttribute(name);
    for (const name of shape.style) out[`style ${name}`] = shape.style.getPropertyValue(name).trim();
    return out;
  };
  function look(run, time) {
    run.looked = time;
    for (const shape of run.due) {
      if (!shape.isConnected) continue;
      if (!run.shapes.has(shape) && run.shapes.size < MOST_SHAPES) run.shapes.set(shape, []);
      const state = stateOf(shape);
      const seen = seenOf(getComputedStyle(shape));
      if (seen > 0 && !run.isSeen) {
        // It has moved before, but nobody saw it.
        run.isSeen = true;
        run.start = time;
        for (const [one, frames] of run.shapes) run.shapes.set(one, frames.slice(-1).map((frame) => ({ ...frame, at: 0 })));
      }
      run.shapes.get(shape)?.push({ at: time - run.start, seen, state });
      if (!run.values.has(shape)) run.values.set(shape, new Map());
      const values = run.values.get(shape);
      for (const [name, value] of Object.entries(state)) {
        const plain = name.replace('style ', '');
        if (!values.has(plain)) values.set(plain, new Set());
        if (values.get(plain).size < 12) values.get(plain).add(value);
        if (values.get(plain).size > 2) run.moved.add(plain);
      }
    }
    run.due.clear();
  }
  const begin = (time) => ({ begun: time, start: time, last: time, looked: -Infinity, y: scrollY, times: 0, due: new Set(), shapes: new Map(), values: new Map(), moved: new Set(), isSeen: false, isSure: false });

  const observer = new MutationObserver((records) => {
    // The time that scripts are told, which is the one of the picture.
    const time = own;
    const touched = new Map();
    for (const { target, attributeName, oldValue } of records) {
      // Some write the same over and over.
      if (!(target instanceof SVGElement) || target.getAttribute(attributeName) === oldValue) continue;
      const drawing = outermost(target);
      if (!drawing || known.has(drawing) || target === drawing) continue;
      if (!touched.has(drawing)) touched.set(drawing, new Set());
      touched.get(drawing).add(target);
    }
    for (const [drawing, shapes] of touched) {
      let run = runs.get(drawing);
      if (!run || (!run.isSure && time - run.last > REST)) runs.set(drawing, (run = begin(time)));
      run.last = time;
      run.times++;
      for (const shape of shapes) run.due.add(shape);
      if (time - run.looked >= STEP) look(run, time);
      if (time - run.start > SURE && run.times > 20) run.isSure = true;
    }
  });
  observer.observe(document, { subtree: true, attributes: true, attributeOldValue: true, attributeFilter: [...GEOMETRY, 'style'] });

  // ----- how it repeats -----------------------------------------------------------------------

  /** Shapes that are moved alike: the same element, drawn by the page or added later. */
  function kindsOf(run, isKnown) {
    const kinds = new Map();
    for (const [shape, frames] of run.shapes) {
      const key = `${shape.localName} ${isKnown(shape)}`;
      if (!kinds.has(key)) kinds.set(key, []);
      kinds.get(key).push({ shape, frames });
    }
    const out = [];
    for (const parts of kinds.values()) {
      const names = new Set();
      for (const { frames } of parts) {
        const changes = new Map();
        frames.forEach(({ state }, i) => {
          for (const name of i ? Object.keys(state) : [])
            if (state[name] !== frames[i - 1].state[name]) changes.set(name, (changes.get(name) ?? 0) + 1);
        });
        // What changes once or twice is set, not moved. One that comes and goes may do so at once.
        for (const [name, times] of changes) if (times > (/opacity|visibility|display/.test(name) ? 1 : 3)) names.add(name);
      }
      if (names.size) out.push(kindOf(parts, [...names], !isKnown(parts[0].shape)));
    }
    return out;
  }
  /** Where a shape is apart from what moves. Only shapes that stand alike can take each other's place. */
  function standOf(shape, frames, names) {
    const { state } = frames.at(-1);
    const { a, b, c, d, e, f } = shape.parentNode?.getCTM?.() ?? {};
    const fixed = Object.keys(state).filter((name) => !names.includes(name) && /^(?!style)|transform|translate|rotate|scale/.test(name));
    return JSON.stringify([[a, b, c, d, e, f].map((n) => Math.round(n * 100)), fixed.map((name) => [name, state[name]])]);
  }
  /** The numbers of its shapes at every look, or `null` where they are not written alike. */
  function kindOf(all, names, isAdded) {
    let form = null;
    const parts = [];
    for (const { shape, frames } of all) {
      const list = [];
      for (const { at, seen, state } of frames) {
        const text = names.map((name) => state[name] ?? '').join('|');
        // Before a shape has all of it, it is not there yet.
        if (names.some((name) => state[name] === undefined)) continue;
        form ??= text.replace(NUMBER, '#');
        if (form !== text.replace(NUMBER, '#')) return { names, parts: null };
        list.push({ at, seen, numbers: (text.match(NUMBER) ?? []).map(Number), values: names.map((name) => state[name]) });
      }
      if (list.length > 1) parts.push({ shape, frames: list, isAdded, stand: standOf(shape, frames, names) });
    }
    const count = parts[0]?.frames[0].numbers.length ?? 0;
    const ranges = Array.from({ length: count }, (_, n) => {
      let [least, most] = [Infinity, -Infinity];
      for (const { frames } of parts) for (const { numbers } of frames) [least, most] = [Math.min(least, numbers[n]), Math.max(most, numbers[n])];
      return most - least;
    });
    return { names, parts, ranges };
  }

  /** How a shape is at a time: its numbers and how much is seen of it. */
  function at({ frames }, time) {
    let [low, high] = [0, frames.length - 1];
    if (time <= frames[0].at) return frames[0];
    if (time >= frames[high].at) return frames[high];
    while (high - low > 1) {
      const middle = (low + high) >> 1;
      if (frames[middle].at <= time) low = middle;
      else high = middle;
    }
    const [a, b] = [frames[low], frames[high]];
    // Between two looks far apart it stood still.
    const share = b.at - a.at > 4 * STEP ? 0 : (time - a.at) / (b.at - a.at);
    return { seen: a.seen + (b.seen - a.seen) * share, numbers: a.numbers.map((n, i) => n + (b.numbers[i] - n) * share) };
  }

  /** Just before a look: a shape that is not seen is not moved either, so nothing was written down. */
  const startOf = (frames, i) => Math.max(frames[i - 1]?.at ?? -STEP, frames[i].at - STEP);
  /** When a shape came into sight and went out of it, as often as both were seen. */
  function stays({ frames, isAdded }) {
    const out = [];
    // One that is added comes into sight with that.
    let from = isAdded && frames[0].seen > 0 ? 0 : null;
    for (let i = 1; i < frames.length; i++) {
      const [was, is] = [frames[i - 1].seen > 0, frames[i].seen > 0];
      // Drawn for the first time in the middle of its way: that is not where it comes into sight.
      if (!was && is && (isAdded || frames[i].at > FIRST)) from = i;
      if (was && !is && from !== null) {
        out.push({ first: from, last: i, from: startOf(frames, from), to: frames[i].at });
        from = null;
      }
    }
    // All of it may have come into sight at once, in the middle of its way: then it began before.
    const [one, next] = [out[0], out[1]?.first ?? frames.findIndex(({ seen }, i) => out[0] && i > out[0].last && seen > 0)];
    if (one && next > 0 && frames[one.first].seen > frames[next].seen + 0.15) out.shift();
    return out;
  }

  /**
   * How different two moments of a kind are, whichever shape is which: when each ray is where the
   * next one was, it looks the same. About 0 for the same, 1 for nothing alike.
   */
  function apart({ parts, ranges }, one, other) {
    const seen = (time) => parts.map((part) => ({ ...at(part, time), stand: part.stand })).filter(({ seen }) => seen > 0);
    const [a, b] = [seen(one), seen(other)];
    const moving = ranges.flatMap((range, n) => (range > 0 ? [n] : []));
    let sum = 0;
    let weight = 0;
    const left = new Set(b);
    for (const shape of a) {
      let [best, nearest] = [Infinity, null];
      for (const candidate of left) {
        if (candidate.stand !== shape.stand) continue;
        let far = Math.abs(shape.seen - candidate.seen);
        for (const n of moving) far += Math.abs(shape.numbers[n] - candidate.numbers[n]) / ranges[n];
        far /= moving.length + 1;
        if (far < best) [best, nearest] = [far, candidate];
      }
      left.delete(nearest);
      sum += nearest ? Math.min(1, best) * shape.seen : shape.seen;
      weight += shape.seen;
    }
    for (const { seen } of left) [sum, weight] = [sum + seen, weight + seen];
    return weight ? sum / weight : 0;
  }

  /** The page goes on while something is worked out. */
  function breaks() {
    let since = clock();
    return async () => {
      if (clock() - since < 6) return;
      await pause(4);
      since = clock();
    };
  }

  /** After how long what moves all the time looks the same again, and from when on. */
  async function periodOf(kinds, end, isLast, twin) {
    const rest = breaks();
    const far = (time, long) => kinds.reduce((sum, kind) => sum + apart(kind, time, time - long), 0) / kinds.length;
    const most = Math.min(end / 1.6, 12_000);
    const distance = async (long) => {
      let sum = 0;
      for (const back of [0, 0.23, 0.5]) {
        sum += far(end - back * long, long);
        await rest();
      }
      return sum / 3;
    };
    // It may have begun slowly.
    const since = async (long, limit) => {
      const alike = (time) => far(time + long, long) <= limit;
      let from = end - 1.5 * long;
      while (from > 0 && alike(from)) {
        from -= 100;
        await rest();
      }
      return { long: Math.round(long), from: Math.max(0, from + 100) };
    };
    // Two drawings on top of each other go on together, so their times must be the same, not only about.
    if (twin && end > 1.6 * twin) {
      const [same, other] = [await distance(twin), await distance(twin / 2)];
      if (same < 0.06 * other) return since(twin, Math.max(2 * same, 0.01 * other));
    }
    const tried = [];
    let highest = 0;
    for (let long = 200; long <= most; long += 50) {
      const own = await distance(long);
      highest = Math.max(highest, own);
      tried.push([long, own]);
      const [before, middle] = [tried.at(-3)?.[1], tried.at(-2)?.[1]];
      if (before === undefined || middle > before || middle > own || middle > highest * 0.25) continue;
      // Near a place where it is alike: where is it best?
      let [best, least] = [tried.at(-2)[0], middle];
      for (let step = 16; step >= 2; step /= 2)
        for (const near of [best - step, best + step]) {
          const value = await distance(near);
          if (value < least) [best, least] = [near, value];
        }
      // It has to be the same but for a hair, or what turns goes on at another place. Where the browser
      // stumbled, that is not seen before some time has gone by.
      if (least > highest * (isLast ? 0.06 : 0.01) || highest < 0.002) continue;
      return since(best, Math.max(2 * least, highest * 0.01));
    }
    return null;
  }

  /** Are some of its shapes seen all the time? */
  function isFull({ parts }, from, to) {
    for (let time = from; time <= to; time += 2 * STEP) if (parts.filter((part) => at(part, time).seen > 0).length < 2) return false;
    return true;
  }

  const median = (list) => [...list].sort((a, b) => a - b)[list.length >> 1];
  /** Those that come and go, such as dots that run along a line: how long until each comes again. */
  function roundsOf({ parts }, end, isLast) {
    const all = parts.map((part) => ({ part, stays: stays(part) }));
    const seen = all.filter(({ part, stays }) => stays.length || part.frames.some(({ seen }) => seen > 0));
    const complete = seen.filter(({ stays }) => stays.length);
    if (!complete.length || complete.length * 3 < seen.length) return null;
    const again = [];
    for (const one of complete)
      for (let i = 0; i < one.stays.length; i++) {
        const { from, to, last } = one.stays[i];
        const { frames } = one.part;
        const shown = frames.findIndex(({ seen }, i) => i > last && seen > 0);
        const next = one.stays[i + 1]?.from ?? (shown > 0 ? startOf(frames, shown) : undefined);
        if (next !== undefined) again.push({ one, long: next - from, hidden: next - to });
      }
    if (!again.length) return { isDone: false };
    // One that is hidden for a part of its way comes sooner or later: most tell the right time.
    const votes = (long) => again.filter((a) => Math.abs(a.long - long) < 0.03 * long).length;
    const long = again.map((a) => a.long).reduce((best, one) => (votes(one) > votes(best) ? one : best));
    // Where one stays in sight for longer than that, all of them go round together.
    const isStaying = ({ frames }) => end - (frames.findLast(({ seen }) => !seen) ?? frames[0]).at > 1.3 * long;
    if (!isLast && seen.some(({ part }) => isStaying(part))) return null;
    const hidden = median(again.map((a) => a.hidden));
    const first = Math.min(...complete.map(({ stays }) => stays[0].from));
    return {
      // One that is seen for the first time after that belongs to the next round.
      isDone: end - first > 1.02 * long && (isLast || end - first > 2.2 * Math.max(...again.map((a) => a.long)) || seen.every(({ part, stays }) => stays.length || part.frames.find(({ seen }) => seen > 0).at > first + long)),
      first,
      all: complete.map(({ part, stays }) => {
        const own = again.find(({ one }) => one.part === part)?.long;
        const lasts = stays[0].to - stays[0].from + hidden;
        return { part, stays, long: own ?? lasts, common: Math.max(long, lasts) };
      }),
    };
  }

  /** The looks that the ones around them do not say. Of a thin line a tenth of a pixel is seen. */
  function needed(frames, names, ranges) {
    const counts = names.map((name, i) => (frames[0].values[i].match(NUMBER) ?? []).length);
    const isShare = names.flatMap((name, i) => Array(counts[i]).fill(/opacity|--/.test(name)));
    const limits = ranges.map((range, n) => (isShare[n] ? 0.02 : Math.min(0.05, 0.01 * range)));
    const keep = new Set([0, frames.length - 1]);
    const split = (from, to) => {
      let [worst, where] = [1, -1];
      const [a, b] = [frames[from], frames[to]];
      for (let i = from + 1; i < to; i++) {
        const share = (frames[i].at - a.at) / (b.at - a.at || 1);
        frames[i].numbers.forEach((n, at) => {
          const off = Math.abs(a.numbers[at] + (b.numbers[at] - a.numbers[at]) * share - n) / (limits[at] || 1e-6);
          if (off > worst) [worst, where] = [off, i];
        });
      }
      if (where < 0) return;
      keep.add(where);
      split(from, where);
      split(where, to);
    };
    split(0, frames.length - 1);
    return [...keep].sort((a, b) => a - b).map((i) => frames[i]);
  }
  /** A shape that is not seen yet, but stands where it will be. */
  const place = (hidden, shown, names) => {
    const values = names.map((name, i) => (/opacity|--/.test(name) ? hidden : shown).values[i]);
    return { ...hidden, values, numbers: (values.join('|').match(NUMBER) ?? []).map(Number) };
  };
  /** With the looks that are missing because nothing changed, or because the shape was not seen. */
  const filled = (frames, names) =>
    frames.flatMap((frame, i) => {
      const before = frames[i - 1];
      // A look may be late by a long frame.
      if (!before || frame.at - before.at <= STEP + FRAME) return [frame];
      const still = { ...before, at: startOf(frames, i) };
      return [before.seen === 0 && frame.seen > 0 ? place(still, frame, names) : still, frame];
    });
  const short = (value) => value.replace(NUMBER, (n) => String(Math.round(Number(n) * 1000) / 1000));

  /**
   * What is needed to play it over and over, or `null` while that is not known. `isLast`: without
   * the shapes of which that is not known, if there is no more time.
   */
  async function solve(run, isKnown, isLast) {
    const end = run.looked - run.start;
    const kinds = kindsOf({ shapes: new Map([...run.shapes].map(([shape, frames]) => [shape, [...frames]])) }, isKnown);
    if (!kinds.length || kinds.some(({ parts }) => !parts)) return null;
    const rounds = kinds.map((kind) => roundsOf(kind, end, isLast));
    for (const [i, kind] of kinds.entries()) {
      if (!rounds[i] || rounds[i].isDone) continue;
      // Each ray may be seen only once on its way round, and all of them look the same again long before.
      const own = await periodOf([kind], end, false, periods.get(run.begun));
      if (!own || !isFull(kind, end - 1.5 * own.long, end)) return null;
      rounds[i] = null;
    }
    const steady = kinds.filter((_, i) => !rounds[i]);
    const period = steady.length ? await periodOf(steady, end, isLast, periods.get(run.begun)) : null;
    if (steady.length && !period) return null;
    const twin = periods.get(run.begun);
    if (period && twin) {
      const times = period.long > twin ? Math.round(period.long / twin) : 1 / Math.round(twin / period.long);
      if (Math.abs(period.long - times * twin) < 0.01 * twin) period.long = times * twin;
    } else if (period) periods.set(run.begun, period.long);
    const out = [];
    // It may have begun a while after the page was scrolled there, and come into sight still later.
    const late = Math.max(0, run.start - scrolled);
    kinds.forEach((kind, i) => {
      const { names, ranges, parts } = kind;
      const say = (shape, frames, from, every) =>
        out.push({ shape, names, from: late + from, every, frames: needed(filled(frames, names), names, ranges).map(({ at, values }) => [Math.round(late + at), values.map(short)]) });
      // Others of them did not change all the time, which has to be said, too.
      for (const shape of run.drawing.querySelectorAll(parts[0].shape.localName)) {
        const state = stateOf(shape);
        if (parts.some((part) => part.shape === shape) || !isKnown(shape) || !isKnown(parts[0].shape) || names.some((name) => state[name] === undefined)) continue;
        out.push({ shape, names, from: 0, every: 1000, frames: [[0, names.map((name) => short(state[name]))]] });
      }
      if (!rounds[i]) {
        const until = period.from + period.long;
        for (const { shape, frames } of parts) {
          const own = frames.filter((frame) => frame.at <= until + STEP);
          // One that is never seen has to be hidden, too.
          const isSeen = own.length > 1 && own.some(({ seen }) => seen > 0);
          say(shape, isSeen ? own : [own.at(-1) ?? frames[0]], period.from, period.long);
        }
        return;
      }
      for (const { part, stays, long, common } of rounds[i].all) {
        // Where the lines go round, too, a dot stays on its line only if it comes as often.
        const every = period ? Math.max(1, Math.ceil(common / period.long - 0.1)) * period.long : Math.round(long);
        const { first, last } = stays.find(({ from }) => !period || from >= period.from) ?? stays[0];
        const start = { ...part.frames[last], at: startOf(part.frames, first) };
        const frames = [place(start, part.frames[first], names), ...part.frames.slice(first, last + 1)];
        // It has done the same before it was seen for all of its way.
        const early = Math.max(period?.from ?? 0, rounds[i].first);
        const sooner = Math.max(0, Math.floor((frames[0].at - early) / every)) * every;
        say(part.shape, frames.map((frame) => ({ ...frame, at: frame.at - sooner })), frames[0].at - sooner, every);
      }
    });
    return out;
  }

  // ----- the answer ---------------------------------------------------------------------------

  const answers = [];
  window.mochiMoving = {
    keepTime,
    /** The page is about to be scrolled. What moved until now was scrolled. */
    forget() {
      toCome = 2;
      runs.clear();
    },
    /**
     * Does something move this property of a shape, although the scrolling is long over? `isKnown`:
     * only where it was looked at and does not come to rest.
     */
    moves(shape, name, isKnown) {
      const drawing = outermost(shape);
      const going = runs.get(drawing);
      const isGoing = !isKnown && going && present() - going.start > ENTRANCE && present() - going.last < REST;
      const run = isGoing ? going : answers.find((answer) => answer.drawing === drawing);
      return Boolean(run) && run.moved.has(name) && Boolean(run.values.get(shape)?.has(name));
    },
    /** What a script writes on the shapes that go on moving, for properties that follow from it. */
    written() {
      const out = [];
      for (const { values, loop } of answers) {
        const names = new Set([...values.values()].flatMap((own) => [...own.keys()]).filter((name) => name.startsWith('--')));
        for (const name of names) {
          const all = new Set([...values.values()].flatMap((own) => [...(own.get(name) ?? [])]));
          if (all.size < 3) continue;
          const shapes = new Set([...values.keys(), ...(loop ?? []).map(({ shape }) => shape)]);
          for (const shape of shapes) out.push([shape, name, [...all].slice(0, 12)]);
        }
      }
      return out;
    },
    /**
     * Looks at every drawing that moves until it is known how it repeats. `isKnown`: an element of
     * the snapshot.
     */
    async done(isKnown) {
      const from = clock();
      // One that goes on is moved again at once. What nobody sees has time until somebody does.
      const goesOn = (run) => run.isSeen && present() - run.last < (run.isSure ? 4 * REST : 60);
      while (true) {
        const now = [...runs].filter(([, run]) => goesOn(run));
        if (!now.length) break;
        await pause(now.some(([, run]) => run.isSure) ? 900 : 100);
        for (const [drawing, run] of now) {
          const long = present() - run.start;
          if (!run.isSure || !goesOn(run) || long < 2500) continue;
          const isLast = long > LONGEST || spent + clock() - from > ALL;
          run.drawing = drawing;
          const loop = await solve(run, isKnown, isLast);
          if (!loop && !isLast) continue;
          known.add(drawing);
          runs.delete(drawing);
          answers.push(Object.assign(run, { loop }));
        }
      }
      // What came to rest was an entrance.
      for (const [drawing, run] of runs) if (run.isSure) runs.delete(drawing);
      spent += clock() - from;
    },
    answers: () => answers,
    /** Milliseconds that only went by for this. */
    spent: () => spent,
  };
})();
