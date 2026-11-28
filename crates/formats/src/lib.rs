//! Decoders for the Ecstatica CD image (ISO-9660, FANT, views, images, sounds, music).
//!
//! A dependency-free, panic-free port of the TypeScript decoders in `src/lib/*.ts`.
//! Every reader bounds-checks its input and reports malformed data through [`Error`]
//! (or `Option`) instead of panicking, so the crate is safe to run on untrusted bytes
//! inside a browser (`wasm32-unknown-unknown`).
//!
//! Modules:
//! * [`iso`]   – ISO-9660 reader over a borrowed or owned byte buffer.
//! * [`fant`]  – the FANT container (events, name tables, scripts, sounds, world map).
//! * [`disc`]  – catalogue over the disc: OFFSETS slots, archive chunks, palette, sounds, subtitles.
//! * [`image`] – "mhwanh" stills and the packed 320×200 views (colour + depth).
//! * [`actor`] – skeletons, pose solving (FK + two-bone IK), actions, scenes, shading ramps.
//! * [`music`] – "Sound Images" sequence parser.

#![forbid(unsafe_code)]

pub mod actor;
pub mod disc;
pub mod fant;
pub mod image;
pub mod iso;
pub mod music;
mod read;

pub use disc::{ChunkKind, Game, Sound, Subtitle};
pub use fant::{Event, Fant};
pub use iso::{Iso, IsoEntry};

use core::fmt;

/// Errors produced while decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A read went past the end of the buffer.
    UnexpectedEof { offset: usize },
    /// A magic number / signature did not match.
    BadSignature { what: &'static str, offset: usize },
    /// A file or resource was not found.
    NotFound(String),
    /// Structurally invalid data.
    Invalid(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnexpectedEof { offset } => write!(f, "unexpected end of data at 0x{offset:x}"),
            Error::BadSignature { what, offset } => write!(f, "no {what} signature at 0x{offset:x}"),
            Error::NotFound(p) => write!(f, "not found: {p}"),
            Error::Invalid(m) => write!(f, "invalid data: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// Crate result type.
pub type Result<T> = core::result::Result<T, Error>;
