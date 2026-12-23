//! Waveforms of sounds whose files are slow to open or long to read: the interface never waits for them, and a clip
//! opened in a monitor shows what there is as soon as it is there.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use egui::Context;
use filmcraft_engine::Session;
use filmcraft_frame::AudioBuffer;
use filmcraft_media::{AudioStreamInfo, FrameRequest, MediaError, MediaInfo, MediaKind, MediaSource, SharedSource};
use filmcraft_project::{FileRecord, FileStamp, ItemId, ItemKind, Label, MediaRef};
use filmcraft_time::{TICKS_PER_SECOND, Tick};

use super::{ASKED_LANES, QueueOptions, peak_cache, pump_peaks, request_peaks};
use crate::FilmcraftApp;

/// How long a test waits for something to show, or a closed gate holds a job, before it gives up.
const PATIENCE: Duration = Duration::from_secs(20);

/// Holds back who passes it until it is opened.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn pass(&self) {
        let open = self.open.lock().unwrap();
        drop(self.changed.wait_timeout_while(open, PATIENCE, |open| !*open).unwrap());
    }
}

/// A sound file: `opening` holds back its open, and `reading` its samples from `free` on.
struct File {
    path: String,
    info: MediaInfo,
    opening: Gate,
    reading: Gate,
    free: i64,
    reached: AtomicBool,
    /// How many reads began at its first sample.
    reads: AtomicUsize,
    /// The test is over: nothing more is read.
    over: AtomicBool,
    /// The threads that opened it.
    opened_on: Mutex<Vec<ThreadId>>,
}

impl MediaSource for File {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn video_frame(&self, _: FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
        Err(MediaError::NoStream("video"))
    }
    fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        if self.over.load(Ordering::SeqCst) {
            return Err(MediaError::Decode("the test is over".into()));
        }
        if start == 0 {
            self.reads.fetch_add(1, Ordering::SeqCst);
        }
        if start >= self.free {
            self.reached.store(true, Ordering::SeqCst);
            self.reading.pass();
        }
        Ok(AudioBuffer { sample_rate, channels: vec![vec![0.5; frames]] })
    }
    fn audio_stream(&self, _: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        self.audio(start, frames, sample_rate)
    }
}

struct Handle(Arc<File>);

impl MediaSource for Handle {
    fn info(&self) -> &MediaInfo {
        self.0.info()
    }
    fn video_frame(&self, request: FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
        self.0.video_frame(request)
    }
    fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        self.0.audio(start, frames, sample_rate)
    }
    fn audio_stream(&self, stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        self.0.audio_stream(stream, start, frames, sample_rate)
    }
}

static FILES: Mutex<Vec<Arc<File>>> = Mutex::new(Vec::new());

fn open_test_file(path: &str) -> Option<Result<SharedSource, MediaError>> {
    let file = FILES.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|f| f.path == path).cloned()?;
    file.opened_on.lock().unwrap().push(std::thread::current().id());
    file.opening.pass();
    Some(Ok(Arc::new(Handle(file))))
}

/// A project over files in a folder of its own.
struct Bench {
    dir: tempfile::TempDir,
    ctx: Context,
    app: FilmcraftApp,
    files: Vec<Arc<File>>,
}

impl Bench {
    fn new() -> Self {
        let (dir, ctx) = (tempfile::tempdir().unwrap(), Context::default());
        // with threads for its jobs, as the app has
        craft::host::Host::builder(craft::host::AppInfo { id: "filmcraft", name: "FilmCraft", version: "0" })
            .jobs(Arc::new(craft::host::ThreadJobs))
            .install(&ctx);
        let mut session = Session::default();
        session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        session.media.register_path_opener(open_test_file);
        session.prefs.media_cache.location = dir.path().join("cache").to_string_lossy().into_owned();
        let mut app = FilmcraftApp::new(session, &ctx);
        pump_peaks(&mut app, &ctx);
        Bench { dir, ctx, app, files: Vec::new() }
    }

    /// A sound of `seconds`, not opened yet: all of it can be read, or only what lies before `free` seconds until its
    /// gate opens.
    fn sound(&mut self, name: &str, seconds: i64, free: Option<i64>) -> (ItemId, Arc<File>) {
        // spelled as the pool opens it: the folder for temporary files may be a symbolic link
        let path = self.dir.path().canonicalize().unwrap().join(name);
        std::fs::write(&path, name).unwrap();
        let info = MediaInfo {
            name: name.into(),
            kind: MediaKind::AudioOnly,
            duration: Tick(seconds * TICKS_PER_SECOND),
            video: None,
            audio_streams: vec![AudioStreamInfo { sample_rate: 48_000, channels: 1, codec: "PCM".into(), bits_per_sample: Some(16) }],
            container: "WAV".into(),
            start_timecode: None,
            drop_frame_timecode: false,
            file_size: None,
        };
        let file = Arc::new(File {
            path: path.to_string_lossy().into_owned(),
            info: info.clone(),
            opening: Gate::default(),
            reading: Gate::default(),
            free: free.map_or(i64::MAX, |s| s * 48_000),
            reached: AtomicBool::new(false),
            reads: AtomicUsize::new(0),
            over: AtomicBool::new(false),
            opened_on: Mutex::default(),
        });
        FILES.lock().unwrap_or_else(PoisonError::into_inner).push(file.clone());
        self.files.push(file.clone());
        let project = Arc::make_mut(&mut self.app.session.project);
        let mut media = project
            .items
            .values()
            .find_map(|i| match &i.kind {
                ItemKind::Media(m) if m.info.has_audio() => Some(m.clone()),
                _ => None,
            })
            .expect("the demo has a sound");
        let read = std::fs::metadata(&path).unwrap();
        let reader = filmcraft_engine::Services::reader(&filmcraft_engine::FsServices, &file.path).unwrap().unwrap();
        (media.media, media.info) = (MediaRef::File { path: file.path.clone() }, info);
        media.last_read = Some(FileRecord {
            file: file.path.clone(),
            stamp: Some(FileStamp::new(read.len(), read.modified().unwrap())),
            identity: Some(filmcraft_engine::relink::identity_of_reader(&*reader).unwrap()),
        });
        (project.add_item(name, Label::Iris, ItemKind::Media(media), None), file)
    }

    /// What the Timeline's painter asks for.
    fn timeline(&self, item: ItemId) -> Option<usize> {
        self.app.tl.peaks.request(&self.app, Some(&self.ctx), item, 0).map(|p| p.len())
    }

    /// The peaks a monitor shows of `item` at this moment.
    fn monitor(&mut self, item: ItemId) -> Option<usize> {
        request_peaks(&mut self.app, &self.ctx, item, 0).map(|p| p.len())
    }

    /// Runs passes of the monitor showing `item` until `until` likes what it shows.
    fn monitor_until(&mut self, item: ItemId, what: &str, until: impl Fn(usize) -> bool) -> usize {
        let start = Instant::now();
        loop {
            if let Some(shown) = self.monitor(item).filter(|shown| until(*shown)) {
                return shown;
            }
            assert!(start.elapsed() < PATIENCE / 2, "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Bench {
    /// Lets go of every job, also when the test failed.
    fn drop(&mut self) {
        for file in &self.files {
            file.over.store(true, Ordering::SeqCst);
            file.opening.open();
            file.reading.open();
        }
        FILES.lock().unwrap_or_else(PoisonError::into_inner).retain(|f| !self.files.iter().any(|mine| Arc::ptr_eq(f, mine)));
    }
}

/// The peaks of `seconds` of sound.
fn peaks_of(seconds: usize) -> usize {
    (seconds * 48_000).div_ceil(256)
}

#[test]
fn a_sound_file_is_opened_away_from_the_interface() {
    let mut bench = Bench::new();
    let (item, file) = bench.sound("theme.mp3", 2, None);
    file.opening.open();
    for asked in 0..2 {
        // the Timeline and then a monitor, of a source not open yet
        bench.app.session.media.clear();
        bench.app.tl.peaks.clear();
        if asked == 0 {
            pump_peaks(&mut bench.app, &bench.ctx);
            let start = Instant::now();
            while bench.timeline(item).is_none() {
                pump_peaks(&mut bench.app, &bench.ctx);
                assert!(start.elapsed() < PATIENCE, "the Timeline shows the sound");
            }
        } else {
            bench.monitor_until(item, "the monitor shows the sound", |shown| shown == peaks_of(2));
        }
    }
    let opened_on = file.opened_on.lock().unwrap();
    assert!(!opened_on.is_empty(), "the premise: the file was opened");
    assert!(!opened_on.contains(&std::thread::current().id()), "no pass of the interface opened the file");
}

#[test]
fn a_monitor_shows_a_long_sound_while_it_is_read() {
    let mut bench = Bench::new();
    let (item, file) = bench.sound("interview.wav", 40, Some(20));
    file.opening.open();
    let shown = bench.monitor_until(item, "what was read of the sound shows", |shown| shown > 0);
    assert!(shown < peaks_of(40), "the rest cannot be read yet");
    assert!(bench.app.tl.peaks.get((item, 0)).is_none(), "a part is not taken for the whole waveform");
    file.reading.open();
    bench.monitor_until(item, "the whole sound shows", |shown| shown == peaks_of(40));
    // its last part shows a moment before the job is done
    let start = Instant::now();
    while bench.app.tl.peaks.get((item, 0)).is_none() {
        assert_eq!(bench.monitor(item), Some(peaks_of(40)), "the whole sound stays on show");
        assert!(start.elapsed() < PATIENCE / 2, "the whole waveform is kept");
    }
    assert_eq!(bench.app.tl.peaks.get((item, 0)).map(|p| p.len()), Some(peaks_of(40)));
}

#[test]
fn a_clip_opened_in_a_monitor_does_not_wait_for_the_sounds_of_the_timeline() {
    let mut bench = Bench::new();
    let long: Vec<_> = (0..QueueOptions::default_lanes()).map(|n| bench.sound(&format!("long {n}.wav"), 40, Some(0))).collect();
    let (clip, file) = bench.sound("clip.wav", 2, None);
    let start = Instant::now();
    while !long.iter().all(|(_, file)| file.reached.load(Ordering::SeqCst)) {
        for (item, file) in &long {
            file.opening.open();
            assert_eq!(bench.timeline(*item), None);
        }
        pump_peaks(&mut bench.app, &bench.ctx);
        assert!(start.elapsed() < PATIENCE / 2, "the premise: every read of the Timeline is under way");
    }
    file.opening.open();
    // the Timeline shows the clip too: its own read of it waits
    assert_eq!(bench.timeline(clip), None);
    bench.monitor_until(clip, "the opened clip shows", |shown| shown == peaks_of(2));
    assert!(long.iter().all(|(item, _)| bench.app.tl.peaks.get((*item, 0)).is_none()), "the premise: the Timeline still reads");
}

/// Going through long recordings one after the other: each is left where it is for the next, and goes on from there.
#[test]
fn a_clip_opened_in_a_monitor_does_not_wait_for_those_opened_before_it() {
    let mut bench = Bench::new();
    // a day each: none is read to its end while the test runs
    let clips: Vec<_> = (0..=ASKED_LANES).map(|n| bench.sound(&format!("day {n}.wav"), 24 * 3600, None)).collect();
    for (item, file) in &clips {
        file.opening.open();
        bench.monitor_until(*item, "each clip shows as it is opened", |shown| shown > 0);
    }
    let (first, file) = &clips[0];
    let left = bench.monitor(*first).expect("what was read of the first clip still shows");
    bench.monitor_until(*first, "its read goes on", |shown| shown > left);
    assert_eq!(file.reads.load(Ordering::SeqCst), 1, "from where it stopped");
}

#[test]
fn a_waveform_in_the_media_cache_shows_before_its_file_is_open() {
    let mut bench = Bench::new();
    let (item, _file) = bench.sound("song.mp3", 2, None);
    let request = bench.app.session.peak_request_unopened(item, 0).expect("a file the project has read has its place in the cache");
    let key = request.key(&filmcraft_engine::FsServices).expect("the file is as the project read it");
    let kept = vec![(-0.25, 0.25); peaks_of(2)];
    peak_cache::store(&request.cache, &key, &kept).unwrap();
    bench.monitor_until(item, "the kept waveform shows while the file still opens", |shown| shown == kept.len());
    assert!(!bench.app.session.media.is_open(&bench.app.session.project, item), "the premise: the file is not open yet");
}

/// A relink while the old file is read: nothing of the old sound shows for the new file.
#[test]
fn what_was_read_of_a_file_does_not_show_for_the_file_it_was_relinked_to() {
    let mut bench = Bench::new();
    let (item, old) = bench.sound("old.wav", 40, Some(20));
    let (other, new) = bench.sound("new.wav", 40, Some(0));
    old.opening.open();
    bench.monitor_until(item, "what was read of the old file shows", |shown| shown > 0);
    let project = Arc::make_mut(&mut bench.app.session.project);
    let ItemKind::Media(relinked) = project.item(other).unwrap().kind.clone() else { panic!("a sound file") };
    project.item_mut(item).unwrap().kind = ItemKind::Media(relinked);
    assert_eq!(bench.monitor(item), None, "nothing is read of the new file yet");
    new.opening.open();
    new.reading.open();
    old.reading.open();
    bench.monitor_until(item, "the new file's sound shows", |shown| shown == peaks_of(40));
}

#[test]
fn a_sound_the_timeline_and_a_monitor_show_is_read_once() {
    let mut bench = Bench::new();
    let (item, file) = bench.sound("one.wav", 40, Some(0));
    file.opening.open();
    let start = Instant::now();
    while !file.reached.load(Ordering::SeqCst) {
        assert_eq!(bench.timeline(item), None);
        pump_peaks(&mut bench.app, &bench.ctx);
        assert!(start.elapsed() < PATIENCE / 2, "the premise: the read is under way");
    }
    for _ in 0..3 {
        assert_eq!((bench.monitor(item), bench.timeline(item)), (None, None));
    }
    file.reading.open();
    bench.monitor_until(item, "the sound shows", |shown| shown == peaks_of(40));
    assert_eq!((file.reads.load(Ordering::SeqCst), file.opened_on.lock().unwrap().len()), (1, 1), "read once and opened once");
}
