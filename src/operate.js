// Runs in a page whose controls are operated one by one (`src/operate.rs`). Installed before the
// page's own scripts, so that whatever a control does stays in the page: nothing asks the visitor,
// opens a window or reaches the clipboard. What the page sends is held back by the browser
// (`src/operate/guard.rs`). Reads the page as `source_capture.js` does, with the node numbers of
// the snapshot the page was captured in.
(() => {
  if (window.top !== window || window.mochiOperate) return;

  // A page may have a class of its own that goes by one of these names.
  const { Map, Set, WeakMap, Promise, Node, MutationObserver } = window;
  // Or put its own functions in the place of these.
  const scrollTo = window.scrollTo.bind(window);
  const clock = performance.now.bind(performance);
  const later = setTimeout.bind(window);
  const paint = requestAnimationFrame.bind(window);
  const pause = (milliseconds) => new Promise((resolve) => later(resolve, milliseconds));

  // ----- what a control may not do ------------------------------------------------------------

  const told = { copied: null, left: null };
  const blank = (prototype, name) => {
    const { value } = Object.getOwnPropertyDescriptor(prototype, name);
    if (typeof value === 'function') prototype[name] = () => {};
  };
  const address = (url) => URL.parse(String(url ?? ''), document.baseURI)?.href ?? null;
  const copied = (text) => {
    told.copied = [...String(text).slice(0, 10000)].join('');
  };
  const instead = {
    open: (url) => {
      told.left = address(url);
      return null;
    },
    alert: () => {},
    confirm: () => false,
    prompt: () => null,
    print: () => {},
  };
  for (const [name, value] of Object.entries(instead)) window[name] = value;
  const clipboard = {
    writeText: async (text) => copied(text),
    write: async (items) => {
      for (const item of items)
        if (item.types.includes('text/plain')) copied(await (await item.getType('text/plain')).text());
    },
  };
  // A page without a secure origin has no clipboard, and its scripts may ask for one first.
  if (window.Clipboard) Object.assign(window.Clipboard.prototype, clipboard);
  const command = Document.prototype.execCommand;
  Document.prototype.execCommand = function (name, ...rest) {
    if (!/^(copy|cut)$/i.test(name)) return command.call(this, name, ...rest);
    const field = document.activeElement;
    const chosen = field && 'selectionStart' in field ? field.value.slice(field.selectionStart, field.selectionEnd) : '';
    copied(chosen || String(getSelection()));
    return true;
  };
  Element.prototype.requestFullscreen = async () => {};
  // What a canvas shows is not written down, and without a graphics card drawing it takes longer
  // than everything else.
  for (const { prototype } of window.mochiScroll ? [] : [window.WebGLRenderingContext, window.WebGL2RenderingContext].filter(Boolean))
    for (const name of Object.getOwnPropertyNames(prototype)) if (/^(draw|clear$)/.test(name)) blank(prototype, name);
  // Nothing asks whether to stay either: the page is never left.
  addEventListener('beforeunload', (event) => event.stopImmediatePropagation(), true);
  /**
   * More than 0 while the page deals with a click or a key: what changes then is its doing. This
   * hears of it before the page does, and lets go after the next picture, or the moment it takes
   * without one.
   */
  let acting = 0;
  let clicked = 0;
  const act = ({ type }) => {
    if (type === 'mousedown') clicked = clock();
    acting++;
    let isOver = false;
    const end = () => {
      if (!isOver) acting--;
      isOver = true;
    };
    paint(() => later(end, 0));
    later(end, 60);
  };
  for (const kind of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click', 'change', 'keydown', 'keyup'])
    addEventListener(kind, act, true);

  // ----- the page as the snapshot has it ------------------------------------------------------

  const OMIT = new Set(['script', 'style', 'noscript', 'template', 'meta', 'link']);
  const isText = (node) => node.nodeType === Node.TEXT_NODE;
  const kept = (node) => isText(node) || (node.nodeType === Node.ELEMENT_NODE && !OMIT.has(node.localName.toLowerCase()));
  const visible = (element) => {
    const { width, height } = element.getBoundingClientRect();
    return width > 1 && height > 1 && element.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  };
  const anyVisible = (node) =>
    !isText(node) && node.isConnected && (visible(node) || [...node.querySelectorAll('*')].some(visible));
  /**
   * What a control has made and left in the page, out of sight: it is made once and shown again,
   * so it is only there while it can be seen.
   */
  const layers = new Set();
  const childrenOf = (node) => [...node.childNodes].filter((child) => kept(child) && !(layers.has(child) && !anyVisible(child)));
  const squeeze = (text) => text.replace(/\s+/g, ' ').trim();
  /** The first characters of a text, none of them cut in two. */
  const first = (text, count) => [...text.slice(0, 2 * count)].slice(0, count).join('');

  const ids = new Map();
  const live = new Map();
  /** How many nodes the snapshot has, and the number the next new one gets. */
  let known = 0;
  let next = 0;
  const number = (node, id) => {
    const before = live.get(id);
    if (before && before !== node) ids.delete(before);
    ids.set(node, id);
    live.set(id, node);
  };

  const keyOf = (node) =>
    isText(node)
      ? first(squeeze(node.data), 40)
      : ['id', 'class', 'role', 'href', 'src', 'name'].map((name) => node.getAttribute(name) ?? '').join('|');

  /** Longest common subsequence, as pairs of places. Very long lists are only compared place by place. */
  const common = (a, b) => {
    if (a.length * b.length > 1_000_000)
      return a.flatMap((key, i) => (key === b[i] ? [[i, i]] : []));
    const table = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
    for (let i = a.length - 1; i >= 0; i--)
      for (let j = b.length - 1; j >= 0; j--)
        table[i][j] = a[i] === b[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    const pairs = [];
    for (let i = 0, j = 0; i < a.length && j < b.length; )
      if (a[i] === b[j]) pairs.push([i++, j++]);
      else if (table[i + 1][j] >= table[i][j + 1]) i++;
      else j++;
    return pairs;
  };

  /**
   * Give the elements of the page the numbers they have in its snapshot. `base` lists the nodes of
   * the snapshot as [parent, tag or null for a text, key]. Returns how many were found again.
   */
  function align(base) {
    const below = base.map(() => []);
    base.forEach(([parent], id) => {
      if (parent >= 0) below[parent].push(id);
    });
    ids.clear();
    live.clear();
    known = next = base.length;
    const stack = [[0, document.documentElement]];
    while (stack.length) {
      const [id, node] = stack.pop();
      number(node, id);
      if (isText(node)) continue;
      const [was, is] = [below[id], childrenOf(node)];
      const tag = (n) => (isText(n) ? null : n.localName);
      const alike = was.length === is.length && was.every((child, i) => base[child][1] === tag(is[i]));
      const pairs = alike
        ? was.map((_, i) => [i, i])
        : common(
            was.map((child) => `${base[child][1]}|${base[child][2]}`),
            is.map((child) => `${tag(child)}|${keyOf(child)}`),
          );
      for (const [i, j] of pairs) stack.push([was[i], is[j]]);
    }
    return live.size;
  }

  /** Every node with its place, its attributes and what only a property says. */
  function look() {
    const seen = new Map();
    const stack = [[document.documentElement, null, null]];
    while (stack.length) {
      const [node, parent, after] = stack.pop();
      if (isText(node)) {
        seen.set(node, { parent, after, text: node.data });
        continue;
      }
      const attributes = {};
      for (const { name, value } of node.attributes) attributes[name] = value;
      if (node.popover) attributes[':popover-open'] = node.matches(':popover-open') ? '' : null;
      if (node.localName === 'dialog') attributes[':modal'] = node.matches(':modal') ? '' : null;
      const checked = node.localName === 'input' && /^(radio|checkbox)$/.test(node.type) ? node.checked : null;
      const children = childrenOf(node);
      const shown = node.checkVisibility({ opacityProperty: true, visibilityProperty: true });
      seen.set(node, { parent, after, attributes, checked, children, shown });
      for (let i = children.length - 1; i >= 0; i--) stack.push([children[i], node, children[i + 1] ?? null]);
    }
    return seen;
  }

  // ----- what changed -------------------------------------------------------------------------

  /**
   * What changes without a control, by the parent of the elements that do: an attribute, `#text`,
   * or `#child` for elements that come and go. Elements that stand side by side take turns: when
   * one of them does it, so do those with a class in common.
   */
  const restless = new WeakMap();
  const isKin = (one, node) => {
    if (one.node === node) return true;
    if (one.name !== node.nodeName) return false;
    return one.classes.length ? one.classes.some((name) => node.classList?.contains(name)) : one.plain && !node.id && !node.classList?.length;
  };
  const isRestless = (node, what, parent = node?.parentNode ?? node) =>
    Boolean(restless.get(parent)?.some((one) => one.what === what && isKin(one, node)));
  const ignore = (node, what, parent = node?.parentNode ?? node) => {
    if (!node || !parent || isRestless(node, what, parent)) return;
    if (!restless.has(parent)) restless.set(parent, []);
    const classes = [...(node.classList ?? [])];
    restless.get(parent).push({ node, name: node.nodeName, classes, plain: !node.id && !classes.length, what });
  };
  /**
   * How many changes show that something changes by itself: one while the page is only watched;
   * some on the way to a control, which scrolls the page; `Infinity` while one is operated.
   */
  let enough = Infinity;
  let changes = new Map();
  let changed = 0;
  /** What a click changed at once: attributes and texts by their node, and the nodes it added. */
  let caused = new Map();
  const isCaused = (node, what) => Boolean(caused.get(node)?.has(what));
  const cause = (node, what) => {
    if (!caused.has(node)) caused.set(node, new Set());
    caused.get(node).add(what);
  };
  const happened = (node, what, parent) => {
    if (isRestless(node, what, parent)) return;
    changed = clock();
    if (acting) cause(node, what);
    if (enough === Infinity) return;
    // Elements that are made anew each time count as one.
    const place = parent ? `${node.nodeName}.${node.getAttribute?.('class') ?? ''}` : '';
    const at = parent ?? node;
    const counts = changes.get(at) ?? {};
    changes.set(at, counts);
    const key = `${what} ${place}`;
    counts[key] = (counts[key] ?? 0) + 1;
    if (counts[key] >= enough) ignore(node, what, parent);
  };
  new MutationObserver((records) => {
    for (const { type, target, attributeName, addedNodes, removedNodes } of records) {
      if (type === 'attributes') happened(target, attributeName);
      else if (type === 'characterData') happened(target, '#text');
      else for (const node of [...addedNodes, ...removedNodes]) if (kept(node)) happened(node, '#child', target);
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  // No attribute says it of these two.
  const toggled = ({ target }) => [':popover-open', ':modal'].forEach((what) => acting && happened(target, what));
  addEventListener('beforetoggle', toggled, true);

  async function watch(milliseconds) {
    enough = 1;
    await pause(milliseconds);
    enough = Infinity;
    return true;
  }

  const moves = () =>
    document.getAnimations().some((animation) => {
      const timing = animation.effect?.getComputedTiming();
      return animation.playState === 'running' && timing && Number.isFinite(timing.endTime) && timing.endTime <= 5000;
    });
  /** Resolves when nothing has changed for a moment: `least` milliseconds from now, `most` at the latest. */
  async function quiet(least, most) {
    const start = clock();
    changed = start;
    const rests = () => clock() - start >= least && clock() - changed >= 150 && !moves();
    while (!rests() && clock() - start < most) await pause(30);
  }

  /** The outermost nodes of `there` that are not at the same place in `here`. */
  function strangers(there, here) {
    const strange = (node) => {
      const [is, was] = [there.get(node), here.get(node)];
      return !was || was.parent !== is.parent;
    };
    return [...there.keys()].filter((node) => {
      const { parent } = there.get(node);
      return parent && strange(node) && !strange(parent) && here.has(parent) && !isRestless(node, '#child', parent);
    });
  }

  /**
   * A script that writes a part of the page again makes new nodes of it. Those that stand where
   * the old ones stood and look like them are the old ones. `whole`: only if their text is the
   * same as well.
   */
  function recognise(was, is, whole) {
    const [gone, came] = [strangers(was, is), strangers(is, was)];
    const by = (list, of) => Map.groupBy(list, (node) => of.get(node).parent);
    const fresh = by(came, is);
    for (const [parent, before] of by(gone, was)) {
      const after = fresh.get(parent);
      if (after?.length !== before.length) continue;
      const pairs = [];
      const same = (a, b) => {
        pairs.push([a, b]);
        const [x, y] = [was.get(a), is.get(b)];
        if (!x || !y || isText(a) !== isText(b)) return false;
        if (isText(a)) return !whole || x.text === y.text;
        if (a.localName !== b.localName || x.children.length !== y.children.length) return false;
        return x.children.every((child, i) => same(child, y.children[i]));
      };
      if (!before.every((node, i) => (whole || isText(node)) && same(node, after[i]))) continue;
      for (const [a, b] of pairs) {
        if (ids.has(a)) number(b, ids.get(a));
        if (whole) continue;
        // One text in place of another: the text changed.
        const [x, y] = [was.get(a), is.get(b)];
        was.set(b, { ...x, parent: y.parent });
        was.delete(a);
      }
    }
  }

  const plain = document.implementation.createHTMLDocument('').createElement('i');
  const words = (value) => (value ?? '').split(/\s+/).filter(Boolean);
  /** The same declarations, however they are written: `height:0` and `height: 0px;`. */
  const declared = (value) => {
    // Not the attribute, which a policy of the page can forbid.
    plain.style.cssText = value ?? '';
    return plain.style.cssText;
  };
  /** Is an attribute what it was? One that was not there may say that nothing is shown. */
  function isBack(name, now, before) {
    if (now === before) return true;
    if (name === 'style') return declared(now) === declared(before);
    if (name === 'class') return words(now).sort().join(' ') === words(before).sort().join(' ');
    return before === null && /^(false|closed|inactive|off)$/.test(now);
  }

  function diff(was, is) {
    recognise(was, is, false);
    const changes = { added: strangers(is, was), removed: strangers(was, is), attributes: [], texts: [], checked: [], sorted: [] };
    for (const [node, now] of is) {
      const then = was.get(node);
      if (!then || then.parent !== now.parent) continue;
      if (isText(node)) {
        if (then.text !== now.text && !isRestless(node, '#text')) changes.texts.push([node, then.text, now.text]);
        continue;
      }
      for (const name of new Set([...Object.keys(then.attributes), ...Object.keys(now.attributes)])) {
        const [a, b] = [then.attributes[name] ?? null, now.attributes[name] ?? null];
        if (!isBack(name, b, a) && !isRestless(node, name)) changes.attributes.push([node, name, a, b]);
      }
      if (then.checked !== now.checked) changes.checked.push([node, now.checked]);
      if (now.children.length > 1 && isSorted(then, now, node)) changes.sorted.push(node);
    }
    return changes;
  }

  /** Do children that an element had before stand in another order? */
  function isSorted(then, now, element) {
    const [was, is] = [new Set(then.children), new Set(now.children)];
    const after = now.children.filter((child) => was.has(child));
    const before = then.children.filter((child) => is.has(child));
    return before.some((child, i) => child !== after[i] && !isRestless(child, '#child', element));
  }

  const amount = (changes) =>
    ['added', 'removed', 'attributes', 'texts', 'checked', 'sorted'].reduce((sum, name) => sum + (changes[name]?.length ?? 0), 0);

  // ----- what is written down -----------------------------------------------------------------

  /**
   * Nodes as `source_capture.js` records them, below `root`, which gets the next free number. A
   * node of the snapshot that only moved is still known by its old number as well.
   */
  function describe(root, tables) {
    const { nodes, strings, stringIds, maps, mapIds } = tables;
    const string = (value) => {
      if (!stringIds.has(value)) stringIds.set(value, strings.push(value) - 1);
      return stringIds.get(value);
    };
    const style = (computed) => {
      const map = [];
      for (const name of computed) map.push([string(name), string(computed.getPropertyValue(name))]);
      const key = JSON.stringify(map);
      if (!mapIds.has(key)) mapIds.set(key, maps.push(map) - 1);
      return mapIds.get(key);
    };
    const mine = new Map();
    const stack = [root];
    while (stack.length) {
      const node = stack.pop();
      const parent = mine.get(node.parentNode) ?? ids.get(node.parentNode);
      mine.set(node, next);
      if (!(ids.get(node) < known)) number(node, next);
      next++;
      if (isText(node)) {
        nodes.push({ parent, kind: 'text', value: node.data });
        continue;
      }
      const secret = node.localName === 'input' && ['password', 'file'].includes(node.type);
      const attributes = [...node.attributes]
        .filter(({ name }) => !(secret && name === 'value'))
        .map(({ name, namespaceURI, value }) => ({ name, namespace: namespaceURI, value }));
      const pseudo = {};
      for (const name of ['::before', '::after']) {
        const computed = getComputedStyle(node, name);
        if (!['none', 'normal'].includes(computed.content)) pseudo[name] = style(computed);
      }
      let control = null;
      if (['input', 'textarea', 'select', 'option', 'details'].includes(node.localName)) {
        const is = (name, type) => (typeof node[name] === type ? node[name] : null);
        control = { value: secret ? null : is('value', 'string'), checked: is('checked', 'boolean'),
          selected: is('selected', 'boolean'), open: is('open', 'boolean') };
      }
      nodes.push({ parent, kind: 'element', tag: node.localName, namespace: node.namespaceURI ?? '', attributes,
        style: style(getComputedStyle(node)), pseudo, control, bounds: boxOf(node) });
      stack.push(...childrenOf(node).reverse());
    }
  }

  /** The box in the page, like those of a snapshot, which is taken before the page is scrolled. */
  function boxOf(node) {
    let fixed = false;
    for (let at = node; at && !fixed; at = at.parentElement) fixed = getComputedStyle(at).position === 'fixed';
    const { x, y, width, height } = node.getBoundingClientRect();
    return { x: x + (fixed ? 0 : scrollX), y: y + (fixed ? 0 : scrollY), width, height };
  }

  /** The page before a control was operated and what it did, one for each control inside another. */
  const marks = [];
  /** Remember the page: what an effect is measured against. */
  function mark(level, control) {
    marks.length = level;
    marks.push({ control, start: look(), looks: looksAround(live.get(control)), last: null, clicked: 0 });
    told.copied = told.left = null;
    caused = new Map();
    return true;
  }

  const LOOK = ('display visibility opacity transform translate scale rotate filter backdropFilter clipPath color ' +
    'backgroundColor backgroundImage backgroundPosition backgroundSize borderTopColor borderRightColor borderBottomColor ' +
    'borderLeftColor borderTopWidth borderBottomWidth boxShadow outlineStyle outlineColor textDecorationLine ' +
    'textDecorationColor strokeDashoffset fill stroke width height zIndex').split(' ');
  /** Written by a script that is done with it, and the same as nothing. */
  const NOTHING = /^(matrix\(1, 0, 0, 1, 0, 0\)|0px|0deg|blur\(0px\))$/;
  const lookOf = (element) => {
    const style = getComputedStyle(element);
    return LOOK.map((name) => String(style[name]).replace(NOTHING, 'none')).join('|');
  };
  /** How the elements around a control look. */
  function looksAround(control) {
    if (!control) return new Map();
    let at = control;
    const isSmall = (element) => element && element !== document.body && element.getElementsByTagName('*').length < 300;
    for (let i = 0; i < 4 && isSmall(at.parentElement); i++) at = at.parentElement;
    return new Map([at, ...at.getElementsByTagName('*')].slice(0, 600).map((element) => [element, lookOf(element)]));
  }

  /** Does a node belong to the control: is it in, or beside, one of the elements around it? */
  function isNear(control, node) {
    const said = control.getAttribute('aria-controls') ?? control.getAttribute('popovertarget') ?? '';
    if (said.split(/\s+/).some((id) => id && document.getElementById(id)?.contains(node))) return true;
    // One that has removed itself was where it stood.
    const { start } = marks.at(-1);
    const above = (at) => (at.isConnected ? at.parentElement : start.get(at)?.parent);
    for (let at = control, i = 0; at && at !== document.body && i < 5; at = above(at), i++) if (at.contains(node)) return true;
    return false;
  }

  /** What has changed since the mark, or `null`. New nodes are numbered on from `next`. */
  function effect(level, control) {
    const changes = diff(marks[level].start, look());
    let unplaced = 0;
    const placed = (list, of) => list.filter((item) => ids.has(of(item)) || (unplaced++, false));
    const last = {
      added: placed(changes.added, (n) => n.parentNode),
      removed: placed(changes.removed, (n) => n),
      attributes: placed(changes.attributes, ([n]) => n),
      texts: placed(changes.texts, ([n]) => n),
      checked: placed(changes.checked, ([n]) => n),
    };
    marks[level].last = last;
    last.ids = new Map([...last.removed, ...[...last.attributes, ...last.texts, ...last.checked].map(([n]) => n)].map((n) => [n, ids.get(n)]));
    // The order of a list has no place in what is written down.
    last.sorted = changes.sorted;
    unplaced += changes.sorted.length;
    if (!amount(changes) && told.copied === null && told.left === null) return null;
    const node = live.get(control);
    const id = (n) => ids.get(n);
    const removed = last.removed.map(id);
    const tables = { nodes: [], strings: [], stringIds: new Map(), maps: [], mapIds: new Map() };
    const start = next;
    const added = last.added.map((root) => {
      let before = root;
      do before = before.nextSibling;
      while (before && (!childrenOf(root.parentNode).includes(before) || last.added.includes(before) || !ids.has(before)));
      const at = next;
      describe(root, tables);
      return { node: at, before: before ? id(before) : null };
    });
    const touched = [...last.added.map((n) => n.parentNode), ...last.attributes.map(([n]) => n),
      ...last.texts.map(([n]) => n), ...last.checked.map(([n]) => n), ...last.sorted,
      ...last.removed.map((n) => marks[level].start.get(n)?.parent)];
    const own = isOwn(node, last);
    return {
      first: start,
      nodes: tables.nodes,
      styles: { strings: tables.strings, maps: tables.maps },
      added,
      removed,
      changed: last.attributes.map(([n, attribute, before, after]) => ({ node: id(n), attribute, before, after })),
      texts: last.texts.map(([n, before, after]) => ({ node: id(n), before, after })),
      checked: last.checked.map(([n, value]) => ({ node: id(n), value })),
      bounds: node?.isConnected ? boxOf(node) : null,
      copied: told.copied,
      left: told.left,
      address: where(),
      unplaced,
      sorted: last.sorted.length > 0,
      own: touched.some((n) => n && own(n)) || [...last.added, ...last.removed].some(own),
      apart: last.added.some((n) => !own(n)),
    };
  }

  /** Is a change the doing of the control: did it come with the click, or does it stand near? */
  const isOwn = (control, last) => {
    const at = new Map();
    const note = (node, what) => at.set(node, [...(at.get(node) ?? []), what]);
    for (const [node, name] of last.attributes) note(node, name);
    for (const [node] of last.texts) note(node, '#text');
    for (const [node] of last.checked) note(node, ':checked');
    for (const node of [...last.added, ...last.removed]) note(node, '#child');
    return (node) => (at.get(node) ?? []).some((what) => isCaused(node, what)) || (Boolean(control) && isNear(control, node));
  };

  /** The last effect was none: what it consists of changes without a control. */
  function forget(level) {
    const { start, last } = marks[level];
    for (const [node, name] of last.attributes) ignore(node, name);
    for (const [node] of last.texts) ignore(node, '#text');
    for (const node of last.added) ignore(node, '#child', node.parentNode);
    for (const node of last.removed) ignore(node, '#child', start.get(node)?.parent);
    return true;
  }

  /** Attributes that a script can leave as it likes, as long as the element looks as before. */
  const FREE = /^(style|class|hidden|data-(?!(state|open|active|selected)$).*|transform|points|d)$/;

  /**
   * What is still there of an effect, by the place in its lists. `closed`: the control is as it
   * was, nothing of what it added is in sight, and nothing that was in sight is gone. What else
   * stays was not its doing. `loose`: the same, but for something that stands elsewhere and did
   * not come with the click, while something else is back.
   */
  function remains(level, control) {
    const { start, looks, last } = marks[level];
    const node = live.get(control);
    const now = look();
    recognise(start, now, true);
    const current = (n) => (n.isConnected ? n : live.get(last.ids.get(n)));
    const stays = { added: [], removed: [], changed: [], texts: [], checked: [], sorted: [] };
    const own = isOwn(node, last);
    /** What was added and is in sight, and what was in sight and is gone: is it the control's? */
    const open = [];
    last.added.forEach((root, i) => {
      // One that stays in the page, but out of sight, is closed.
      if (!root.isConnected || !(isText(root) ? squeeze(root.data) : anyVisible(root))) return;
      stays.added.push(i);
      open.push(own(root));
    });
    const wasShown = (n) => {
      const was = start.get(n);
      if (!was) return false;
      return isText(n) ? Boolean(squeeze(was.text)) && Boolean(start.get(was.parent)?.shown) : was.shown || was.children.some(wasShown);
    };
    last.removed.forEach((root, i) => {
      if (current(root)?.isConnected) return;
      stays.removed.push(i);
      const parent = start.get(root)?.parent;
      if (wasShown(root)) open.push(own(root) || Boolean(node && parent) && isNear(node, parent));
    });
    const looksAsBefore = (n, is) => (looks.has(n) ? looks.get(n) === lookOf(n) : !start.get(n)?.shown && !is.shown);
    // Off in a way of its own, neither as before nor as with the control on: `height: 0px` where
    // nothing stood.
    const otherwise = new Set();
    last.attributes.forEach(([n, name, before, after], i) => {
      const is = now.get(current(n));
      const value = is?.attributes[name] ?? null;
      if (is && isBack(name, value, before)) return;
      if (is && !isBack(name, value, after)) {
        if (FREE.test(name) && looksAsBefore(current(n), is)) return;
        otherwise.add(i);
      }
      stays.changed.push(i);
    });
    last.texts.forEach(([n, before], i) => {
      if (current(n)?.data !== before) stays.texts.push(i);
    });
    last.checked.forEach(([n, value], i) => {
      if (current(n)?.checked !== !value) stays.checked.push(i);
    });
    last.sorted.forEach((n, i) => {
      const [then, is] = [start.get(n), now.get(n)];
      if (then && is && isSorted(then, is, n)) stays.sorted.push(i);
    });
    // Its own state says it, when it has one.
    const ofIt = last.attributes.flatMap(([n, name], i) => (n === node ? [[name, i]] : []));
    const said = ofIt.filter(([name]) => /^(aria-|open$|data-(state|open|active|selected)$)/.test(name));
    const ownStays =
      (said.length ? said : ofIt).some(([, i]) => stays.changed.includes(i)) ||
      stays.checked.some((i) => last.checked[i][0] === node);
    const says = ofIt.length > 0 || last.added.length > 0 || last.checked.some(([n]) => n === node);
    const count = Object.values(stays).reduce((sum, list) => sum + list.length, 0);
    const isOff = !ownStays && !stays.sorted.length && (says || count === 0 || count * 2 < amount(last));
    const closed = isOff && !open.length;
    if (closed && says) stays.changed = stays.changed.filter((i) => !otherwise.has(i));
    const goes = (list, those) => list.some((change, i) => own([change].flat()[0]) && !those.includes(i));
    const isRestBack = goes(last.added, stays.added) || goes(last.attributes, stays.changed);
    const loose = isOff && isRestBack && !open.includes(true);
    return { closed, loose, stays };
  }

  /** The page is back: what the control has made and left out of sight is not there for the next one. */
  function shut(level) {
    for (const root of marks[level].last.added) if (root.isConnected && !isText(root) && !anyVisible(root)) layers.add(root);
  }

  // ----- the controls -------------------------------------------------------------------------

  const STATES = ['aria-expanded', 'aria-selected', 'aria-pressed', 'aria-checked'];
  const CONTROLS =
    'button, [role=button], [role=tab], [role=switch], [role=radio], [role=checkbox], [role=menuitem],' +
    '[role=combobox], [aria-expanded], [aria-haspopup], [aria-pressed], [popovertarget],' +
    'input[type=radio], input[type=checkbox]';
  const CONSENT = ['cookie', 'consent', 'gdpr', 'onetrust', 'didomi', 'usercentrics']
    .flatMap((word) => [`[id*="${word}" i]`, `[class*="${word}" i]`, `[aria-label*="${word}" i]`]).join(',');
  /** The same said to the visitor: a bar or a window about it, with an answer to choose. */
  const TOPIC = /\bcookies?\b|consent|gdpr|dsgvo|rgpd/i;
  const ANSWER = new RegExp(
    '^(accept|allow|(i )?agree|reject|decline|refuse|deny|only necessary|necessary only|essential|got it|ok|' +
      '(alle )?akzeptieren|zustimmen|ablehnen|nur notwendige|(tout )?accepter|(tout )?refuser|aceptar|rechazar|' +
      'accetta|rifiuta|accepteren|weigeren|aceitar|rejeitar|同意|接受|拒)', 'i');
  const CLOSES = new RegExp(
    '^((close|dismiss|cancel|schließen|abbrechen|fermer|annuler|cerrar|cancelar|chiudi|annulla|sluiten|annuleren|fechar)' +
      '(?![\\p{L}\\p{N}])|[×✕✖✗⨯╳]|x$|閉じる|关闭|關閉|닫기)', 'iu');

  const nameOf = (element) =>
    first(
      squeeze(
        element.getAttribute('aria-label') || element.textContent || element.getAttribute('title') ||
          element.querySelector('img[alt]')?.alt || element.labels?.[0]?.textContent || '',
      ),
      80,
    );
  /** What the pointer meets: an input that is out of sight is operated by its label. */
  const faceOf = (element) => (element.localName === 'input' && !visible(element) ? element.labels?.[0] : null) ?? element;
  const leads = (element) => {
    const link = element.closest('a[href]');
    return link && !/^(#|javascript:)/i.test(link.getAttribute('href').trim() || '#') ? link : null;
  };

  /** Links that may open something when the pointer is on them. */
  const LINKS = 'header a[href], nav a[href]';

  /** Why a control is only hovered, or `null`. */
  function refuses(element) {
    if (!element.matches(CONTROLS)) return 'is a link';
    const form = element.form ?? element.closest('form');
    if (element.matches('[disabled], [aria-disabled=true]') || element.closest('[inert], fieldset[disabled]')) return 'disabled';
    if (leads(element)) return 'follows a link';
    if (form && element.localName === 'button' && element.type !== 'button') return 'submits a form';
    if (element.matches('[role=menuitem]:not([aria-haspopup], [aria-expanded])') || isOffered(element)) return 'does what a menu offers';
    return null;
  }

  /** Does a control answer whether the visitor may be followed? That is nobody's to say. */
  function asksForConsent(element) {
    const named = element.closest(CONSENT);
    if (named && named !== document.documentElement && named !== document.body) return true;
    for (let at = element.parentElement; at && at !== document.body; at = at.parentElement) {
      const { textContent } = at;
      if (textContent.length > 3000 || at.matches('main') || at.querySelector('main, h1')) return false;
      if (!TOPIC.test(textContent)) continue;
      if ([...at.querySelectorAll('button, a, [role=button]')].some((button) => ANSWER.test(nameOf(button)))) return true;
    }
    return false;
  }

  /**
   * Is a control one of several to choose from, in something that has just come into sight and
   * holds nothing else? What a menu offers is not chosen, whatever the page calls a menu.
   */
  function isOffered(element) {
    const { start, control } = marks.at(-1) ?? {};
    const opener = live.get(control);
    if (!opener || start.get(element)?.shown) return false;
    if (element.matches('[aria-haspopup], [popovertarget], input') || STATES.some((name) => element.hasAttribute(name))) return false;
    let layer = element;
    while (layer.parentElement && layer.parentElement !== document.body && !layer.parentElement.contains(opener)) layer = layer.parentElement;
    const ENTRIES = 'a, button, [role=button], [role^=menuitem]';
    const entries = [...layer.querySelectorAll(ENTRIES)].filter((entry) => !layer.contains(entry.parentElement.closest(ENTRIES)));
    const said = entries.reduce((sum, entry) => sum + squeeze(entry.textContent).length, 0);
    return entries.length > 1 && squeeze(layer.textContent).length <= said * 1.1 + entries.length;
  }

  /** The header, the footer or a navigation of the site, which are not in the text of a page. */
  function landmarkOf(element) {
    const found = element.closest('header, footer, nav');
    return found && !found.parentElement?.closest('main, article, section') ? found.localName : null;
  }

  /**
   * The controls a visitor sees, those that say what they do first. `key` and `nth` name one at
   * every width and on every page that has it.
   */
  function controls() {
    const seen = new Map();
    const rank = (element) => {
      if (element.matches('[aria-haspopup], [aria-expanded], [popovertarget], [role=combobox]')) return 0;
      if (element.matches('[role=tab], [role=radio], [role=switch], [role=checkbox], [aria-pressed], input')) return 1;
      return element.closest('header, nav') ? 2 : 3;
    };
    const list = [];
    const width = Math.max(innerWidth, document.documentElement.scrollWidth);
    for (const element of document.querySelectorAll(`${CONTROLS}, ${LINKS}`)) {
      const attribute = (name) => element.getAttribute(name) ?? '';
      const classes = attribute('class').split(/\s+/).filter((c) => !/active|open|selected|current|checked|pressed/i.test(c));
      const inside = [...element.children].map((child) => child.localName).join(' ');
      const kind = [element.localName, attribute('role'), attribute('aria-haspopup'), classes.sort().join('.'), inside].join('|');
      const key = `${kind}|${nameOf(element)}`;
      const nth = seen.get(key) ?? 0;
      seen.set(key, nth + 1);
      const id = ids.get(element);
      const face = faceOf(element);
      if (id === undefined || !visible(face)) continue;
      const box = face.getBoundingClientRect();
      // What waits beside the page, like a closed drawer, is out of reach.
      if (box.right + scrollX <= 0 || box.bottom + scrollY <= 0 || box.left + scrollX >= width) continue;
      list.push({
        id, kind, key, nth, named: nameOf(element) !== '', rank: rank(element),
        states: STATES.some((name) => element.hasAttribute(name)) || element.hasAttribute('aria-haspopup'),
        landmark: landmarkOf(element),
        closes: CLOSES.test(nameOf(element)),
        skip: asksForConsent(element) ? 'asks for consent' : null,
        refuses: refuses(element),
      });
    }
    return list;
  }

  /**
   * Bring a control to where there is room below it. One in a bar that stays in place is operated
   * at the top of the page, where the snapshot was taken.
   */
  function approach(id) {
    const element = live.get(id);
    if (!element?.isConnected) return false;
    const face = faceOf(element);
    let stays = false;
    for (let at = face; at && !stays; at = at.parentElement) stays = /^(fixed|sticky)$/.test(getComputedStyle(at).position);
    if (stays && scrollY) scrollTo({ top: 0, behavior: 'instant' });
    const { top, bottom } = face.getBoundingClientRect();
    if (top < 0 || bottom > innerHeight * 0.6) face.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
    return true;
  }

  const at = (x, y) => {
    let found = document.elementFromPoint(x, y);
    while (found?.shadowRoot?.elementFromPoint(x, y) && found.shadowRoot.elementFromPoint(x, y) !== found)
      found = found.shadowRoot.elementFromPoint(x, y);
    return found;
  };

  /** Where the pointer reaches a control and nothing else, or `null` when something covers it. */
  function aim(id) {
    const element = live.get(id);
    if (!element?.isConnected) return null;
    const face = faceOf(element);
    const { x, y, width, height } = face.getBoundingClientRect();
    for (const [across, down] of [[0.5, 0.5], [0.25, 0.5], [0.75, 0.5], [0.5, 0.25], [0.5, 0.75], [0.1, 0.5], [0.9, 0.5]]) {
      const [px, py] = [x + width * across, y + height * down];
      if (px <= 0 || py <= 0 || px >= innerWidth || py >= innerHeight) continue;
      const hit = at(px, py);
      // Another control inside this one would be operated instead.
      if (hit && face.contains(hit) && (hit.closest(CONTROLS) ?? element) === element) return { x: px, y: py };
    }
    return null;
  }

  /** A place for the pointer where nothing reacts, as far from a control as possible. */
  function away(id) {
    const shown = marks.flatMap(({ last }) => last?.added ?? []);
    const from = live.get(id)?.getBoundingClientRect() ?? { x: 0, y: 0, width: 0, height: 0 };
    const [cx, cy] = [from.x + from.width / 2, from.y + from.height / 2];
    const [right, bottom] = [innerWidth - 2, innerHeight - 2];
    const places = [[2, bottom], [right, bottom], [2, 2], [right, 2], [2, bottom / 2], [right, bottom / 2], [right / 2, bottom]];
    const busy = ([x, y]) => {
      const hit = at(x, y);
      return Boolean(hit?.closest(`a, input, textarea, select, ${CONTROLS}`)) || shown.some((root) => root.contains(hit));
    };
    const distance = ([x, y]) => Math.hypot(x - cx, y - cy);
    const [x, y] = places.sort((a, b) => busy(a) - busy(b) || distance(b) - distance(a))[0];
    return { x, y };
  }

  /** The members of the same control that the last effect turned off: operating one is the way back. */
  function others(level, id) {
    const { last } = marks[level];
    const element = live.get(id);
    const tokens = (value) => new Set((value ?? '').split(/\s+/).filter(Boolean));
    const own = last.attributes.filter(([n]) => n === element);
    const gained = own.filter(([, name]) => name === 'class')
      .flatMap(([, , before, after]) => [...tokens(after)].filter((token) => !tokens(before).has(token)));
    const turnedOff = ([n, name, before, after]) => {
      if (n === element || !n.matches?.(CONTROLS)) return false;
      if (STATES.includes(name)) return before === 'true' && after !== 'true';
      if (name !== 'class' || n.localName !== element.localName) return false;
      return gained.some((token) => tokens(before).has(token) && !tokens(after).has(token));
    };
    const found = last.attributes.filter(turnedOff).map(([n]) => ids.get(n));
    const unchecked = last.checked.filter(([n, value]) => n !== element && !value).map(([n]) => ids.get(n));
    return [...new Set([...found, ...unchecked])].filter((other) => other !== undefined);
  }

  /** Scroll through the page once: what comes into the page on the way is there from then on. */
  async function visit() {
    const [step, end] = [Math.max(400, innerHeight * 0.8), clock() + 5000];
    for (let y = 0; y < document.documentElement.scrollHeight && clock() < end; y += step) {
      scrollTo({ top: y, behavior: 'instant' });
      await pause(50);
    }
    scrollTo({ top: 0, behavior: 'instant' });
    await pause(200);
    return true;
  }

  const where = () => location.origin + location.pathname;

  // ----- the steps ----------------------------------------------------------------------------
  // Every question takes the browser a moment, so each asks for all that the next step needs.

  /** Before a control is operated: where the pointer reaches it. */
  async function ready(level, id) {
    changes = new Map();
    enough = 4;
    const found = approach(id);
    await quiet(50, 3000);
    enough = Infinity;
    if (!found) return { at: null };
    mark(level, id);
    return { at: aim(id) };
  }

  /** Tooltips take their time. Most are on what has no text of its own, or says that it has two states. */
  const mayTell = (element) =>
    element?.matches('[data-state], [aria-describedby], [aria-label], [title]') || !squeeze(element?.textContent ?? '');

  /**
   * What is different now, with the pointer on the control. `how`: `hover`, `wait` for what comes
   * late, or `click`. `outer`: a click closed what showed the control, and `more` things came into
   * sight in its place.
   */
  async function seen(level, id, how) {
    if (how === 'click') marks[level].clicked = clicked;
    const late = how === 'wait' || (how === 'hover' && mayTell(live.get(id)));
    await quiet(late ? 800 : 250, 4000);
    const outer = how === 'click' && level > 0 && remains(level - 1, marks[level - 1].control).closed;
    const found = { effect: effect(level, id), away: away(id), outer, more: 0 };
    if (outer) found.more = marks[level].last.added.filter(anyVisible).length;
    return found;
  }

  const all = (stays) => Object.values(stays).every((list) => !list.length);

  /**
   * Is the page back? Some things take a moment to go. `leads`: something was done that should
   * lead back, so that what is still there afterwards, came by itself and stands elsewhere, is
   * nobody's doing.
   */
  async function back(level, id, tries, leads) {
    await quiet(200, 4000);
    let is = remains(level, id);
    for (let n = 1; n < tries && !(is.closed && all(is.stays)); n++) {
      await quiet(250, 4000);
      is = remains(level, id);
    }
    if (leads && is.loose) is.closed = true;
    if (is.closed) shut(level);
    return is;
  }

  /** The same after a click or a key that should lead back. The focus shows nothing any more. */
  function undone(level, id) {
    document.activeElement?.blur?.();
    return back(level, id, 3, true);
  }

  /**
   * The pointer has left. When the page is not back: what stays, what can be operated now, and
   * what may lead back.
   */
  async function left(level, id, tries) {
    const is = await back(level, id, tries, false);
    if (is.closed) return is;
    const after = { effect: effect(level, id), controls: controls(), others: others(level, id), reached: aim(id) !== null, away: away(id) };
    return { ...is, after: { ...after, waits: isDisabled(live.get(id)) || isNote(level) } };
  }

  const isDisabled = (element) => Boolean(element?.matches(':disabled, [aria-disabled=true]'));

  /** Is what was added a note that goes by itself? Many pages show one, for longer than a control. */
  function isNote(level) {
    const { added } = marks[level].last;
    const says = (element) =>
      element.matches('[role=status], [role=alert], [aria-live]') || /toast|snack|notif|alert|flash/i.test(element.getAttribute('class') ?? '');
    return added.length > 0 && added.every((root) => {
      if (isText(root) || !root.isConnected || root.matches('dialog, [role=dialog]')) return false;
      if (root.querySelector('dialog, [role=dialog], h1, h2, input, select, textarea')) return false;
      // It may stand in a box of its own, or in one for all of them.
      for (let at = root; at; at = at.children.length === 1 ? at.firstElementChild : null) if (says(at)) return true;
      return root.parentElement !== document.body && says(root.parentElement);
    });
  }

  /** Does the page come back by itself? `took`: when, since the control was clicked. */
  async function wait(level, id, milliseconds) {
    const end = clock() + (isNote(level) ? 2.5 : 1) * milliseconds;
    let is = remains(level, id);
    let shutAt = null;
    // What else goes may take a moment longer.
    while (!(is.closed && all(is.stays)) && clock() < (shutAt === null ? end : shutAt + 1000)) {
      await pause(100);
      is = remains(level, id);
      if (is.closed) shutAt ??= clock();
    }
    if (is.loose) is.closed = true;
    if (is.closed) shut(level);
    return { ...is, took: is.closed ? Math.max(1, Math.round((shutAt ?? clock()) - marks[level].clicked)) : 0 };
  }

  /** Before a click that leads back: where, or `null`. */
  async function reach(id) {
    if (isDisabled(live.get(id)) || !approach(id)) return null;
    await quiet(50, 3000);
    return aim(id);
  }

  const { stringify } = JSON;
  /**
   * An answer in JSON, without halves of characters that a page has cut in two, and whatever old
   * libraries have taught lists to say of themselves.
   */
  function say(answer) {
    for (const { prototype } of [Object, Array, String, Number]) delete prototype.toJSON;
    return stringify(answer ?? null).replace(/\\\\|\\ud[89a-f]../g, (part) => (part === '\\\\' ? part : '\ufffd'));
  }

  /** The elements and texts of the snapshot in the page, with their numbers. */
  const numbers = () => [...ids].filter(([, id]) => id < known);

  window.mochiOperate = { say, align, numbers, visit, watch, where, controls, away, ready, seen, back, undone, left, wait, reach, forget };
})();
