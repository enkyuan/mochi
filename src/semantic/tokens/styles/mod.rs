//! Declaration-to-class translation: per-element Tailwind utilities (with responsive and state
//! variants) and shared recipes, with a cascade-based equality proof. See `docs/tokens.md`.
pub mod align;
pub mod base;
pub mod classes;
pub mod closing;
pub mod emit;
pub mod layers;
pub mod par;
pub mod run;
pub mod switches;
pub mod tailwind;
pub mod verify;
