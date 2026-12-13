use std::{
    cell::Cell,
    io::{BufWriter, Read, Stdout, Write},
    sync::{Arc, LazyLock},
};

use anyhow::Result;
use parking_lot::{Mutex, MutexGuard};

use crate::shared::tmux::IS_TMUX;

pub struct Tty {
    reader: TtyReader,
    writer: TtyWriter,
}

impl Tty {
    pub fn new() -> Self {
        Tty { reader: TtyReader::new(), writer: TtyWriter::new() }
    }

    pub fn reader(&self) -> TtyReader {
        self.reader.get()
    }

    pub fn writer(&self) -> TtyWriter {
        self.writer.get()
    }
}

pub struct TtyWriter {
    stdout: Arc<Mutex<FrameOutput>>,
}

thread_local! {
    /// Set on the UI thread: everything it writes is collected and sent to the
    /// terminal in one piece per frame by [`TtyWriter::present`].
    static DEFER: Cell<bool> = const { Cell::new(false) };
}

/// Synchronized output (DEC private mode 2026): the terminal shows nothing of a
/// frame until all of it arrived, so text, cleared areas and images change in a
/// single step. Terminals without support ignore the mode. `RMPC_NO_SYNC=1`
/// turns it off.
static SYNC_OUTPUT: LazyLock<bool> =
    LazyLock::new(|| std::env::var_os("RMPC_NO_SYNC").is_none_or(|v| v.is_empty() || v == "0"));

/// Collect this thread's terminal output until [`TtyWriter::present`].
pub fn defer_output(on: bool) {
    DEFER.with(|d| d.set(on));
}

fn deferred() -> bool {
    DEFER.with(Cell::get)
}

/// Terminal output. Writes from the UI thread are kept in `frame` and sent as
/// one write per frame; any other thread writes straight through.
pub struct FrameOutput {
    frame: Vec<u8>,
    stdout: BufWriter<Stdout>,
}

impl FrameOutput {
    fn present(&mut self) -> std::io::Result<()> {
        if self.frame.is_empty() {
            return self.stdout.flush();
        }
        let sync = *SYNC_OUTPUT;
        let mut out = Vec::with_capacity(self.frame.len() + 16);
        if sync {
            out.extend_from_slice(b"\x1b[?2026h");
        }
        out.extend_from_slice(&self.frame);
        if sync {
            out.extend_from_slice(b"\x1b[?2026l");
        }
        self.frame.clear();
        if self.frame.capacity() > 4 << 20 {
            self.frame.shrink_to(256 << 10);
        }
        self.stdout.flush()?;
        self.stdout.get_mut().write_all(&out)?;
        self.stdout.get_mut().flush()
    }
}

impl Write for FrameOutput {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if deferred() {
            self.frame.extend_from_slice(buf);
            Ok(buf.len())
        } else {
            self.stdout.write(buf)
        }
    }

    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        if deferred() {
            self.frame.extend_from_slice(buf);
            Ok(())
        } else {
            self.stdout.write_all(buf)
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if deferred() { Ok(()) } else { self.stdout.flush() }
    }
}

pub struct TtyReader {
    stdin: Arc<Mutex<std::io::Stdin>>,
}

impl TtyReader {
    pub fn new() -> Self {
        Self { stdin: Arc::new(Mutex::new(std::io::stdin())) }
    }

    pub(super) fn get(&self) -> Self {
        Self { stdin: Arc::clone(&self.stdin) }
    }
}

impl TtyWriter {
    pub fn new() -> Self {
        Self {
            stdout: Arc::new(Mutex::new(FrameOutput {
                frame: Vec::with_capacity(64 << 10),
                stdout: BufWriter::new(std::io::stdout()),
            })),
        }
    }

    pub(super) fn get(&self) -> Self {
        Self { stdout: Arc::clone(&self.stdout) }
    }

    pub fn lock(&self) -> MutexGuard<'_, FrameOutput> {
        self.stdout.lock()
    }

    /// Send everything collected since the last frame as one synchronized
    /// update.
    pub fn present(&self) -> std::io::Result<()> {
        self.stdout.lock().present()
    }
}

impl Write for TtyWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stdout.lock().write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stdout.lock().flush()
    }
}

impl Read for TtyReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stdin.lock().read(buf)
    }
}

impl Tty {
    pub fn query_term(query: &str, read_until: impl Fn((u8, &str)) -> bool) -> Result<String> {
        let query = if *IS_TMUX {
            format!("\x1bPtmux;{}\x1b\\", query.replace('\x1b', "\x1b\x1b"))
        } else {
            query.to_string()
        };

        let stdin = rustix::stdio::stdin();
        let termios_orig = rustix::termios::tcgetattr(stdin)?;
        let mut termios = termios_orig.clone();

        termios.local_modes &= !rustix::termios::LocalModes::ICANON;
        termios.local_modes &= !rustix::termios::LocalModes::ECHO;
        termios.special_codes[rustix::termios::SpecialCodeIndex::VTIME] = 1;
        termios.special_codes[rustix::termios::SpecialCodeIndex::VMIN] = 0;

        rustix::termios::tcsetattr(stdin, rustix::termios::OptionalActions::Drain, &termios)?;

        rustix::io::write(rustix::stdio::stdout(), query.as_bytes())?;

        let mut buf: String = String::new();
        loop {
            let mut charbuffer = [0; 1];
            rustix::io::read(stdin, &mut charbuffer)?;

            buf.push(charbuffer[0].into());

            if !read_until((charbuffer[0], &buf)) {
                break;
            }
        }

        rustix::termios::tcsetattr(stdin, rustix::termios::OptionalActions::Now, &termios_orig)?;

        Ok(buf)
    }

    pub fn query_device_attrs(query: &str) -> Result<String> {
        let result = Self::query_term(query, |(char, buf)| {
            !(char == b'c'
                && buf.contains('\x1b')
                && buf.rsplit('\x1b').next().is_some_and(|s| s.starts_with("[?"))
                || char == b'\0')
        });
        log::debug!(result:?; "devattr response");

        result
    }
}
