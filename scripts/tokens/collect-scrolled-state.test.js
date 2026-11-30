import { expect, test } from 'bun:test';
import { elementPaths, summarize, visibleAtEnd } from './collect-scrolled-state.js';

// The parts of a DOM element `elementPaths` reads, spelled as a browser spells them: an HTML
// element's tagName is upper case, an SVG element's keeps its case (`style`, `linearGradient`).
const el = (localName, cls, children = [], svg = false) => ({
  localName,
  tagName: svg ? localName : localName.toUpperCase(),
  className: svg ? { baseVal: cls } : cls,
  getAttribute: (name) => (name === 'class' ? cls : null),
  children,
});

test('paths skip what a capture omits, by local name in any namespace, like src/source_capture.js', () => {
  const svg = (children) => el('svg', 'icon', children, true);
  const body = el('body', '', [
    el('script', ''),
    el('div', 'card hero', [el('style', ''), el('p', 'copy')]),
    svg([el('style', '', [], true), el('linearGradient', 'g', [], true), el('path', 'p', [], true)]),
    el('template', ''),
    el('section', 'end'),
  ]);
  const { paths, names } = elementPaths(body);
  expect(paths).toEqual(['0', '0.0', '1', '1.0', '1.1', '2']);
  expect(names).toEqual([
    ['0', 'div', 'card'],
    ['0.0', 'p', 'copy'],
    ['1', 'svg', 'icon'],
    ['1.0', 'lineargradient', 'g'],
    ['1.1', 'path', 'p'],
    ['2', 'section', 'end'],
  ]);
});

const base = { viewport: '1440x900', scrollHeight: 100, properties: ['opacity', 'visibility'] };

test('a revealed element is listed as changed, and as shown when it is visible at the end', () => {
  const r = summarize({
    ...base,
    all: [['0', 'div', 'card']],
    atLoad: [['0', 'hidden']],
    atEnd: [['1', 'visible']],
    shown: ['0'],
  });
  expect(r.version).toBe(3);
  expect(r.changed[0][3].opacity).toEqual(['0', '1']);
  expect(r.shown).toEqual(['0']);
});

test('summarize keeps the shown list it is given: an element that changed but is not shown stays out', () => {
  const r = summarize({
    ...base,
    all: [['0', 'div', 'hero']],
    atLoad: [['1', 'visible']],
    atEnd: [['0', 'hidden']],
    shown: [],
  });
  expect(r.shown).toEqual([]);
  expect(r.changed.length).toBe(1);
});

test('an element that is not shown at the end is not listed: faded, pinned or hidden, itself or through an ancestor', () => {
  // `visibleAtEnd` reads only `getComputedStyle`, `parentElement` and the box.
  const root = { style: {} };
  const shown = { display: 'block', opacity: '1', position: 'static', visibility: 'visible' };
  const node = (style, parentElement = root, size = 10) => ({
    style: { ...shown, ...style },
    parentElement,
    getBoundingClientRect: () => ({ width: size, height: size }),
  });
  const body = node({});
  const faded = node({ opacity: '0.005' }, body);
  const pinned = node({ position: 'sticky' }, body);
  const gone = node({ display: 'none' }, body);
  const all = [
    node({}, body),
    node({}, faded),
    node({}, pinned),
    node({}, gone),
    node({ visibility: 'hidden' }, body),
    node({}, body, 0),
  ];
  globalThis.document = { documentElement: root };
  globalThis.getComputedStyle = (el) => el.style;
  try {
    expect(visibleAtEnd(all, ['0', '1.0', '2.0', '3.0', '4', '5'])).toEqual(['0']);
  } finally {
    delete globalThis.document;
    delete globalThis.getComputedStyle;
  }
});
