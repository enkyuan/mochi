import { expect, test } from 'bun:test';
import { elementPaths, summarize } from './collect-scrolled-state.js';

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

test('an element that is not shown at the end is not listed, whatever it did on the way', () => {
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
