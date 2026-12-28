//! Core logic of the native Dancing Mascots, free of any windowing or audio code so it can be
//! unit-tested anywhere (including Linux CI).

pub mod analyser;
pub mod config;
pub mod fullscreen;
pub mod gifload;
pub mod scale;
pub mod tempo;
