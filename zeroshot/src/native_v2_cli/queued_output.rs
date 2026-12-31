//! An output whose slow reader does not hold up the command.
use std::io::{Error, ErrorKind, Result, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

enum Job {
    Write(Vec<u8>),
    /// Answered when everything queued before it is written.
    Flush(Sender<()>),
}

/// Hands everything to a thread that owns the real writer. Writing never waits, so the queue has no
/// limit; only `flush` waits. What is not flushed can be lost when the process ends.
///
/// The first error of the real writer ends the thread. A later `write` or `flush` returns it.
pub struct QueuedOutput {
    jobs: Sender<Job>,
    /// Taken when its error is returned.
    writer: Option<JoinHandle<Result<()>>>,
}

impl QueuedOutput {
    pub fn new(writer: impl Write + Send + 'static) -> Result<Self> {
        let (jobs, queue) = channel();
        let writer = std::thread::Builder::new()
            .name("queued-output".to_owned())
            .spawn(move || write_queue(writer, &queue))?;
        Ok(Self {
            jobs,
            writer: Some(writer),
        })
    }

    /// Why the thread takes no more jobs.
    fn failure(&mut self) -> Error {
        match self.writer.take().map(JoinHandle::join) {
            Some(Ok(Err(error))) => error,
            Some(Ok(Ok(())) | Err(_)) => Error::other("the writer of the output ended early"),
            None => Error::new(ErrorKind::BrokenPipe, "the output failed before"),
        }
    }
}

impl Write for QueuedOutput {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        match self.jobs.send(Job::Write(bytes.to_vec())) {
            Ok(()) => Ok(bytes.len()),
            Err(_) => Err(self.failure()),
        }
    }

    fn flush(&mut self) -> Result<()> {
        let (done, flushed) = channel();
        // A job that the ended thread cannot take or leaves behind drops `done`.
        let _ = self.jobs.send(Job::Flush(done));
        flushed.recv().map_err(|_| self.failure())
    }
}

fn write_queue(mut writer: impl Write, queue: &Receiver<Job>) -> Result<()> {
    for job in queue {
        match job {
            Job::Write(bytes) => {
                writer.write_all(&bytes)?;
                writer.flush()?;
            }
            Job::Flush(done) => {
                // Whoever asked waits for the answer.
                let _ = done.send(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "queued_output/tests.rs"]
mod tests;
