//! A reader that pauses, and one that goes away.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};

use super::*;

/// Takes nothing until the other end of `released` is dropped.
struct Paused {
    released: Receiver<()>,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Write for Paused {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        let _ = self.released.recv();
        self.written.lock().assert_value().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn only_a_flush_waits_for_a_paused_reader() {
    let (release, released) = channel();
    let written = Arc::new(Mutex::new(Vec::new()));
    let paused = Paused {
        released,
        written: Arc::clone(&written),
    };
    let mut output = QueuedOutput::new(paused).assert_value();
    // More than any pipe holds.
    let lines = (0..100)
        .map(|number| format!("{number}{}\n", " ".repeat(10_000)))
        .collect::<Vec<_>>();

    for line in &lines {
        output.write_all(line.as_bytes()).assert_value();
    }

    assert_eq!(written.lock().assert_value().len(), 0);
    let reading = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            reading.store(true, Ordering::SeqCst);
            drop(release);
        });
        output.flush().assert_value();
        assert!(reading.load(Ordering::SeqCst), "the flush did not wait");
    });
    assert!(*written.lock().assert_value() == lines.concat().into_bytes());
}

/// Takes one line and refuses the next one.
struct Closing {
    attempts: Arc<Mutex<usize>>,
}

impl Write for Closing {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        let mut attempts = self.attempts.lock().assert_value();
        *attempts += 1;
        match *attempts {
            1 => Ok(bytes.len()),
            _ => Err(Error::other("nobody reads")),
        }
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// The output after its second line, which fails unseen, and the number of attempts to write.
fn closing() -> (QueuedOutput, Arc<Mutex<usize>>) {
    let attempts = Arc::new(Mutex::new(0));
    let writer = Closing {
        attempts: Arc::clone(&attempts),
    };
    let mut output = QueuedOutput::new(writer).assert_value();
    output.write_all(b"first\n").assert_value();
    output.flush().assert_value();
    output.write_all(b"second\n").assert_value();
    (output, attempts)
}

fn assert_told_once(mut output: QueuedOutput, attempts: &Mutex<usize>) {
    for error in [
        output.write_all(b"more\n").assert_error(),
        output.flush().assert_error(),
    ] {
        assert!(!error.to_string().contains("nobody reads"), "{error}");
    }
    assert_eq!(*attempts.lock().assert_value(), 2);
}

#[test]
fn a_flush_returns_the_first_error_once() {
    let (mut output, attempts) = closing();

    let error = output.flush().assert_error().to_string();

    assert_eq!(error, "nobody reads");
    assert_told_once(output, &attempts);
}

#[test]
fn a_later_write_returns_the_first_error_once() {
    let (mut output, attempts) = closing();

    let error = loop {
        if let Err(error) = output.write_all(b"third\n") {
            break error.to_string();
        }
        std::thread::sleep(Duration::from_millis(1));
    };

    assert_eq!(error, "nobody reads");
    assert_told_once(output, &attempts);
}
