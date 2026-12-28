//! BarrowFS offline fsck library.
//!
//! The public entry point is [`check_image`]. It reads a BarrowFS image through
//! an [`ImageReader`] (a positional-read abstraction: the checker never sees a
//! filesystem path), validates the read-only metadata and returns a canonical
//! [`Report`].

pub mod engine;
pub mod format;
pub mod image_gen;

pub use format::*;

use std::io;

/// Positional read interface supplied to the checker.
///
/// The benchmark harness wraps the image file in a counting implementation, so
/// the checker cannot widen this interface and cannot open the image itself.
pub trait ImageReader {
    /// Image length in bytes.
    fn len(&self) -> u64;
    /// True when the image has no bytes at all.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Fill `buf` from `offset`; returns the number of bytes read.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

/// Parse and validate one image. Deterministic: equal bytes in, equal report bytes out.
pub fn check_image(reader: &mut dyn ImageReader) -> Result<Report, FsError> {
    engine::check(reader)
}
