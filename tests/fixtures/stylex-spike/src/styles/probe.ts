import * as stylex from '@stylexjs/stylex'

// The values browser-check.ts looks for. No browser default produces them.
export const probe = stylex.create({
  box: {
    color: 'rgb(12, 34, 56)',
    paddingTop: '13px',
    backgroundColor: { default: 'rgb(250, 240, 230)', ':hover': 'rgb(1, 2, 3)' },
    marginLeft: { default: '7px', '@media (min-width: 5000px)': '9px' },
    // A token defined in global.css, and a property the global reset also sets.
    borderTopColor: 'var(--spike-accent)',
    letterSpacing: '3px',
  },
})
