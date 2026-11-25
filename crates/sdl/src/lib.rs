//! The `sdl` terminal app: the three stage cards and the popups, drawn from the state alone
//! ([`view`]), the app's own view state and what it turns keys and clicks into ([`app`]), and the
//! event loop ([`screen`]). Forms are `sdl_form`; the pipeline is on the other side of
//! `sdl_core`'s handle and is never named here.

pub mod app;
pub mod effects;
pub mod fmt;
pub mod glyph;
pub mod keys;
pub mod rate;
pub mod screen;
pub mod theme;
pub mod view;
pub mod wake;
