import { expect, test } from 'bun:test';
import { summarize } from './collect-scrolled-state.js';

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
