use std::{
    fmt,
    io::{self, Write},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
};
use tracing_subscriber::{
    fmt::{
        FmtContext, FormatEvent, FormatFields,
        format::{Format, Json, Writer},
    },
    registry::LookupSpan,
};

pub(crate) const RECORD_BYTES: usize = 8192;
pub(crate) const QUEUE_RECORDS: usize = 256;
pub(crate) static COUNTERS: Counters = Counters::new();

pub(crate) struct Counters {
    pub(crate) full: AtomicU64,
    pub(crate) oversize: AtomicU64,
    pub(crate) errors: AtomicU64,
    pub(crate) disconnected: AtomicU64,
    pub(crate) written: AtomicU64,
    pub(crate) abandoned: AtomicU64,
}
impl Counters {
    const fn new() -> Self {
        Self {
            full: AtomicU64::new(0),
            oversize: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            disconnected: AtomicU64::new(0),
            written: AtomicU64::new(0),
            abandoned: AtomicU64::new(0),
        }
    }
    pub(crate) fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({"queue_full": self.full.load(Ordering::Relaxed), "format_dropped": self.oversize.load(Ordering::Relaxed), "sink_errors": self.errors.load(Ordering::Relaxed), "disconnected": self.disconnected.load(Ordering::Relaxed), "written": self.written.load(Ordering::Relaxed), "abandoned":self.abandoned.load(Ordering::Relaxed), "queue_records":QUEUE_RECORDS, "record_bytes":RECORD_BYTES})
    }
}

struct Record {
    bytes: [u8; RECORD_BYTES],
    length: usize,
    pending: Option<&'static Counters>,
}
impl Default for Record {
    fn default() -> Self {
        Self {
            bytes: [0; RECORD_BYTES],
            length: 0,
            pending: None,
        }
    }
}
impl Drop for Record {
    fn drop(&mut self) {
        if let Some(counters) = self.pending {
            counters.abandoned.fetch_add(1, Ordering::Relaxed);
        }
    }
}
impl fmt::Write for Record {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.len() > RECORD_BYTES - self.length {
            return Err(fmt::Error);
        }
        self.bytes[self.length..self.length + text.len()].copy_from_slice(text.as_bytes());
        self.length += text.len();
        Ok(())
    }
}

pub(crate) struct BoundedFormat(Format<Json>);
pub(crate) fn formatter() -> BoundedFormat {
    BoundedFormat(tracing_subscriber::fmt::format().json())
}
impl<S, N> FormatEvent<S, N> for BoundedFormat
where
    S: tracing::Subscriber + for<'lookup> LookupSpan<'lookup>,
    N: for<'writer> FormatFields<'writer> + 'static,
{
    fn format_event(
        &self,
        context: &FmtContext<'_, S, N>,
        mut output: Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> fmt::Result {
        let mut record = Record::default();
        if self
            .0
            .format_event(context, Writer::new(&mut record), event)
            .is_err()
        {
            COUNTERS.oversize.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        output
            .write_str(std::str::from_utf8(&record.bytes[..record.length]).map_err(|_| fmt::Error)?)
    }
}

#[derive(Clone)]
pub(crate) struct Sink {
    sender: SyncSender<Box<Record>>,
    counters: &'static Counters,
}
pub(crate) struct RecordWriter {
    sink: Sink,
    record: Option<Box<Record>>,
    invalid: bool,
}
impl Sink {
    pub(crate) fn start<W: Write + Send + 'static>(output: W) -> io::Result<Self> {
        Self::start_with(output, &COUNTERS)
    }
    fn start_with<W: Write + Send + 'static>(
        mut output: W,
        counters: &'static Counters,
    ) -> io::Result<Self> {
        let (sender, receiver) = mpsc::sync_channel::<Box<Record>>(QUEUE_RECORDS);
        std::thread::Builder::new()
            .name("soulsteads-router-audit".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    while let Ok(mut record) = receiver.recv() {
                        output.write_all(&record.bytes[..record.length])?;
                        output.flush()?;
                        record.pending = None;
                        counters.written.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok::<_, io::Error>(())
                }));
                drop(receiver);
                if !matches!(result, Ok(Ok(()))) {
                    counters.errors.fetch_add(1, Ordering::Release);
                }
            })?;
        Ok(Self { sender, counters })
    }
    fn writer(&self) -> RecordWriter {
        RecordWriter {
            sink: self.clone(),
            record: Some(Box::new(Record::default())),
            invalid: false,
        }
    }
}
impl<'writer> tracing_subscriber::fmt::MakeWriter<'writer> for Sink {
    type Writer = RecordWriter;
    fn make_writer(&'writer self) -> Self::Writer {
        self.writer()
    }
}
impl Write for RecordWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let record = self.record.as_mut().unwrap();
        if bytes.len() > RECORD_BYTES - record.length {
            self.invalid = true;
        }
        if !self.invalid {
            record.bytes[record.length..record.length + bytes.len()].copy_from_slice(bytes);
            record.length += bytes.len();
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Drop for RecordWriter {
    fn drop(&mut self) {
        let mut record = self.record.take().unwrap();
        if self.invalid {
            self.sink.counters.oversize.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if record.length == 0 {
            return;
        }
        if record.bytes[record.length - 1] != b'\n' {
            self.sink.counters.errors.fetch_add(1, Ordering::Relaxed);
            return;
        }
        record.pending = Some(self.sink.counters);
        match self.sink.sender.try_send(record) {
            Ok(()) => {}
            Err(TrySendError::Full(mut record)) => {
                record.pending = None;
                self.sink.counters.full.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(mut record)) => {
                record.pending = None;
                self.sink
                    .counters
                    .disconnected
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests;
