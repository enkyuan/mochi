//! Declaration-to-class translation: per-element Tailwind utilities (with responsive and state
//! variants) and shared recipes, with a cascade-based equality proof. See `docs/tokens.md`.
pub mod align;
pub mod attribute;
pub mod base;
pub mod classes;
pub mod closing;
pub mod compose;
pub mod contained;
pub mod emit;
pub mod inherited;
pub mod layers;
pub mod names;
pub mod normal;
pub mod par;
pub mod run;
pub mod switches;
pub mod tailwind;
pub mod verify;
