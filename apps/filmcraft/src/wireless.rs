//! Bluetooth outputs: wake the headphones before the first sound, and keep them awake for a while.
//!
//! Headphones on Bluetooth sleep while nothing plays. The link takes most of a second to wake, and
//! what is sent meanwhile is lost: a short sound was never heard at all. So a stream on a sleeping
//! link plays silence for [`WAKE`] before its mixer (and the clock) starts, and once a stream
//! closes a silent one keeps the link awake for [`KEEP`]. Then the headphones are free again, for
//! a phone they are also paired with. Other outputs have no [`Link`] and are not touched.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use filmcraft_engine::settings::AudioHardwarePrefs;

/// The silence a sleeping link is woken with.
pub(crate) const WAKE: Duration = Duration::from_millis(800);
/// How long the link stays awake after the last stream on it closed.
const KEEP: Duration = Duration::from_secs(30);
/// Without a device callback for this long, the link counts as asleep.
const GAP: Duration = Duration::from_millis(500);

/// Whether a CoreAudio device UID is a Bluetooth output's: the headphones' address, then `:output`
/// (`AA-BB-CC-DD-EE-FF:output`). cpal does not report the transport type, and asking CoreAudio for
/// it needs `unsafe`, which ADR 0001 keeps away from audio output.
pub(crate) fn is_bluetooth_uid(uid: &str) -> bool {
    let Some(address) = uid.strip_suffix(":output") else { return false };
    let mut parts = 0;
    address.split(['-', ':']).all(|part| {
        parts += 1;
        part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit())
    }) && parts == 6
}

/// Which output to keep awake.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Output {
    pub(crate) hw: AudioHardwarePrefs,
    pub(crate) document_rate: Option<u32>,
    pub(crate) uid: String,
}

/// The state of the Bluetooth link, shared by every stream on it: one stream's sound wakes it for
/// the next one.
pub(crate) struct Link {
    epoch: Instant,
    uid: Mutex<String>,
    /// When the running callbacks began and when the last one was, in µs since `epoch` plus one; 0 = never.
    since: AtomicU64,
    last: AtomicU64,
    keeper: Sender<Output>,
}

impl Link {
    /// The link, with `open` opening the silent stream (on a thread of its own, which then owns it:
    /// `cpal::Stream` is `!Send`).
    pub(crate) fn new<S>(open: impl FnMut(&Output) -> Option<S> + Send + 'static) -> Self {
        Self::keeping(KEEP, open)
    }

    fn keeping<S>(keep: Duration, open: impl FnMut(&Output) -> Option<S> + Send + 'static) -> Self {
        let (keeper, outputs) = channel();
        if let Err(e) = std::thread::Builder::new().name("filmcraft-wireless".into()).spawn(move || run_keeper(&outputs, keep, open)) {
            log::warn!("the thread that keeps wireless headphones awake could not start: {e}");
        }
        Self { epoch: Instant::now(), uid: Mutex::default(), since: AtomicU64::new(0), last: AtomicU64::new(0), keeper }
    }

    /// A stream opens on the device `uid`: another device than before starts asleep.
    pub(crate) fn select(&self, uid: &str) {
        let mut current = self.uid.lock().unwrap_or_else(PoisonError::into_inner);
        if *current != uid {
            uid.clone_into(&mut current);
            self.last.store(0, Ordering::SeqCst);
        }
    }

    pub(crate) fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    /// A device callback runs at `now`. Returns whether the headphones already play what they get.
    pub(crate) fn tick(&self, now: Duration) -> bool {
        let at = stamp(now);
        if self.asleep(at) {
            self.since.store(at, Ordering::SeqCst);
        }
        self.last.store(at, Ordering::SeqCst);
        self.awake(now)
    }

    /// Whether sound sent at `now` is heard.
    pub(crate) fn awake(&self, now: Duration) -> bool {
        let at = stamp(now);
        !self.asleep(at) && at.saturating_sub(self.since.load(Ordering::SeqCst)) >= micros(WAKE)
    }

    fn asleep(&self, at: u64) -> bool {
        let last = self.last.load(Ordering::SeqCst);
        last == 0 || at.saturating_sub(last) > micros(GAP)
    }

    /// Keep `output` awake for [`KEEP`] from now on.
    pub(crate) fn hold(&self, output: Output) {
        if self.keeper.send(output).is_err() {
            log::warn!("the thread that keeps wireless headphones awake is gone");
        }
    }
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

fn stamp(now: Duration) -> u64 {
    micros(now).saturating_add(1)
}

/// The keeper thread: owns the silent stream and closes it `keep` after the last request.
fn run_keeper<S>(outputs: &Receiver<Output>, keep: Duration, mut open: impl FnMut(&Output) -> Option<S>) {
    let mut held: Option<(S, Output)> = None;
    loop {
        let next = if held.is_some() { outputs.recv_timeout(keep) } else { outputs.recv().map_err(RecvTimeoutError::from) };
        match next {
            Ok(output) if held.as_ref().is_some_and(|(_, current)| *current == output) => {}
            Ok(output) => {
                // the old device is let go first
                drop(held.take());
                held = open(&output).map(|stream| (stream, output));
            }
            Err(RecvTimeoutError::Timeout) => held = None,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn output(uid: &str) -> Output {
        Output { hw: AudioHardwarePrefs::default(), document_rate: None, uid: uid.into() }
    }

    #[test]
    fn only_a_bluetooth_address_is_a_bluetooth_output() {
        assert!(is_bluetooth_uid("AC-80-0A-12-34-EF:output"));
        assert!(is_bluetooth_uid("ac:80:0a:12:34:ef:output"));
        for other in ["BuiltInSpeakerDevice", "AC-80-0A-12-34-EF:input", "AC-80-0A-12-34:output", "AppleUSBAudioEngine:Maker:DAC:1:output", ":output", ""] {
            assert!(!is_bluetooth_uid(other), "{other}");
        }
    }

    #[test]
    fn the_link_wakes_once_and_sleeps_after_a_pause() {
        let link = Link::new(|_| None::<()>);
        link.select("a");
        assert!(!link.awake(ms(0)));
        for t in (0..800).step_by(10) {
            assert!(!link.tick(ms(t)), "still waking at {t} ms");
        }
        assert!(link.tick(ms(800)));
        // another stream takes over within moments: still awake
        assert!(link.tick(ms(1_200)));
        // nothing was sent for longer: asleep, and it has to wake again
        assert!(!link.awake(ms(2_000)));
        assert!(!link.tick(ms(2_000)));
        assert!(!link.tick(ms(2_400)));
        assert!(link.tick(ms(2_800)));
        link.select("a");
        assert!(link.awake(ms(2_800)), "the same headphones");
        link.select("b");
        assert!(!link.awake(ms(2_800)), "other headphones are asleep");
    }

    struct Silent(Sender<&'static str>);

    impl Drop for Silent {
        fn drop(&mut self) {
            let _ = self.0.send("closed");
        }
    }

    #[test]
    fn a_silent_stream_holds_the_link_for_a_limited_time() {
        let (log, events) = channel();
        let link = Link::keeping(ms(300), move |_| {
            let _ = log.send("opened");
            Some(Silent(log.clone()))
        });
        let wait = ms(5_000);
        link.hold(output("a"));
        link.hold(output("a"));
        assert_eq!(events.recv_timeout(wait), Ok("opened"));
        assert_eq!(events.recv_timeout(wait), Ok("closed"), "the second request opened nothing, and the headphones are let go");
        link.hold(output("a"));
        assert_eq!(events.recv_timeout(wait), Ok("opened"));
        link.hold(output("b"));
        assert_eq!(events.recv_timeout(wait), Ok("closed"), "the old device closes before the new one opens");
        assert_eq!(events.recv_timeout(wait), Ok("opened"));
        drop(link);
        assert_eq!(events.recv_timeout(wait), Ok("closed"));
    }
}
