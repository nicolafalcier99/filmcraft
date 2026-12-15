//! Craft Link, the client side: an EffectCraft composition placed in a FilmCraft timeline.
//!
//! A `.craftlink` file is imported like any media file. Its frames and audio come live from
//! EffectCraft, started as a helper process with no window (see the `craft-link` crate).
//!
//! - `source`: the media source a link file opens as.
//! - `watch`: which project file a link file follows, so a save there refreshes the item.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable))]

pub mod source;
pub mod watch;
