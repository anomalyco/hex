//! Stdout for the `hex` commands. A reader that stops early
//! (`hex settings list | head`) closes the pipe; that is not a failure, and
//! `println!` would panic on it.

use std::fmt::Display;
use std::io::{self, ErrorKind, StdoutLock, Write};

/// A writer that drops the rest of its output once the reader is gone. Every
/// other error is returned.
pub(crate) struct UntilClosed<W> {
    inner: W,
    closed: bool,
}

impl<W: Write> UntilClosed<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            closed: false,
        }
    }

    /// Runs `write` while the reader is there, and gives `dropped` after.
    fn attempt<T>(
        &mut self,
        dropped: T,
        write: impl FnOnce(&mut W) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.closed {
            return Ok(dropped);
        }
        match write(&mut self.inner) {
            Err(error) if error.kind() == ErrorKind::BrokenPipe => {
                self.closed = true;
                Ok(dropped)
            }
            result => result,
        }
    }
}

impl<W: Write> Write for UntilClosed<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.attempt(bytes.len(), |inner| inner.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.attempt((), W::flush)
    }
}

/// Stdout, locked.
pub(crate) fn lock() -> UntilClosed<StdoutLock<'static>> {
    UntilClosed::new(io::stdout().lock())
}

/// Prints `text` as it is.
pub(crate) fn text(text: impl Display) -> io::Result<()> {
    let mut out = lock();
    write!(out, "{text}")?;
    out.flush()
}

/// Prints `text` and a newline.
pub(crate) fn line(line: impl Display) -> io::Result<()> {
    text(format_args!("{line}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes one write, then fails the rest with `0`.
    struct FailsAfterOne(ErrorKind, usize);

    impl Write for FailsAfterOne {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.1 += 1;
            if self.1 == 1 {
                Ok(bytes.len())
            } else {
                Err(self.0.into())
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(self.0.into())
        }
    }

    #[test]
    fn a_closed_reader_ends_the_output_quietly() {
        let mut out = UntilClosed::new(FailsAfterOne(ErrorKind::BrokenPipe, 0));
        for _ in 0..4 {
            out.write_all(b"line\n").unwrap();
        }
        out.flush().unwrap();
        assert_eq!(out.inner.1, 2, "nothing is written after the pipe closes");
    }

    #[test]
    fn other_write_errors_are_still_reported() {
        let mut out = UntilClosed::new(FailsAfterOne(ErrorKind::StorageFull, 0));
        out.write_all(b"line\n").unwrap();
        let error = out.write_all(b"line\n").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::StorageFull);
        assert!(out.flush().is_err());
    }
}
