//! Recovered film pipeline and camera profiles for the Dazz Cam 2.18 look.
//!
//! The crate is deliberately free of UI and platform code so the same pipeline
//! can power the desktop preview, the Android build and offline batch export.

pub mod profile;
pub mod render;

pub use profile::{Grade, Profile, PROFILES};
pub use render::{render, NoTextures, RenderOptions, Textures};

pub mod photo;
pub mod film_strip;
