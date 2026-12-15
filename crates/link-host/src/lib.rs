//! Craft Link, the server side: FilmCraft sequences served to EffectCraft.
//!
//! `FilmCraft --link-serve` and `filmcraft-cli link-serve` run [`craft_link::server::serve_stdio`]
//! over the host in `host`. Projects are opened read only.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable))]

pub mod audio;
pub mod frame;
pub mod host;
pub mod project_cache;
pub mod targets;
