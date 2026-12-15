//! A `.craftlink` file opened as a media source, against a helper process.
//!
//! The helper is craft-link's fake one (`crates/craft-link/examples/fake_helper.rs`): one target,
//! id "1" named "Fake", 64x36 at 25 fps, 50 frames, stereo at 48 kHz, a picture that depends on
//! the frame number, and the stamp of the real project file. Cargo builds an example with the
//! tests of the package that owns it, so build it first:
//!
//! ```text
//! cargo test -p craft-link --no-run
//! cargo test -p filmcraft-link --test it
//! ```
//!
//! Without the binary each test prints a line that starts with SKIPPED and tests nothing. The line
//! goes to the standard error itself, so it shows without `--nocapture` too.
//!
//! Every test points `craft_link::locate` at the same fake helper, so the process-wide override
//! and the one shared client per application are safe to use from parallel tests. A test that
//! needs another helper belongs in a test binary of its own.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use craft_link::{App, CreateSpec, LinkFile, Rate};
use filmcraft_media::{FrameRequest, MediaSource, SharedSource};

/// The fake helper's one target.
const TARGET: &str = "1";
/// A frame in the middle of the fake composition, away from both ends.
const FRAME: i64 = 20;
/// The variable `craft_link::locate` reads before anything else.
const HELPER_VARIABLE: &str = "CRAFT_LINK_EFFECTCRAFT";
/// A project file with no specification in it: the fake helper serves its own composition.
const FIRST_SAVE: &[u8] = br#"{"fake":"first save"}"#;
/// Longest a test body may take. Only a helper that never answers reaches it.
const BUDGET_SECS: u64 = 120;

/// Where Cargo puts the example: `target/<profile>/examples/fake_helper`, beside the `deps`
/// folder this test binary runs from.
fn built_fake_helper() -> Result<PathBuf, String> {
    // Named outright (as the engine's Craft Link tests take it), else looked for from this test
    // binary upwards: Cargo runs it from `target/<profile>/deps` or, in its newer layout, from
    // `target/<profile>/build/<package>/<hash>/out`, and the example is in `target/<profile>/examples`.
    if let Some(named) = std::env::var_os("CRAFT_LINK_FAKE_HELPER").filter(|v| !v.is_empty()).map(PathBuf::from) {
        return if named.is_file() { Ok(named) } else { Err(format!("CRAFT_LINK_FAKE_HELPER names {}, which is not a file", named.display())) };
    }
    let exe = std::env::current_exe().map_err(|e| format!("the test binary's own path is unknown: {e}"))?;
    let name = format!("fake_helper{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .take(6)
        .map(|folder| folder.join("examples").join(&name))
        .find(|helper| helper.is_file())
        .ok_or_else(|| format!("examples/{name} is not built above {} (run `cargo test -p craft-link --no-run` first)", exe.display()))
}

/// Whether two paths name one file, however each is spelled.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The fake helper, set as the EffectCraft every link in this process starts. `None` after a
/// printed note when it cannot be used.
fn fake_helper(test: &str) -> Option<PathBuf> {
    static HELPER: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let found = HELPER.get_or_init(|| {
        let helper = built_fake_helper()?;
        craft_link::locate::set_override(App::Effectcraft, Some(helper.clone()));
        // What a link starts from here on must be the fake and nothing else. The variable wins
        // over the override: with another program in it these tests would talk to that program
        // (an installed EffectCraft, perhaps), so the search itself is asked what it starts.
        let started = craft_link::locate::find(App::Effectcraft).map_err(|e| e.to_string())?;
        if !same_file(&started.program, &helper) {
            return Err(format!("a link would start {} and not the fake helper (is {HELPER_VARIABLE} set?)", started.program.display()));
        }
        Ok(helper)
    });
    match found {
        Ok(helper) => Some(helper.clone()),
        Err(why) => {
            // Written to the standard error itself, not with `eprintln!`: the test harness hides
            // what a passing test prints, and a run that tested nothing must show that it did.
            let _ = std::io::stderr().write_all(format!("SKIPPED ({test}): {why}\n").as_bytes());
            None
        }
    }
}

/// Runs a test body on a thread of its own and fails when it does not end: a helper that hangs
/// must fail the test, not hold the build line.
fn within_budget(body: impl FnOnce() + Send + 'static) {
    let (done, wait) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        body();
        let _ = done.send(());
    });
    match wait.recv_timeout(Duration::from_secs(BUDGET_SECS)) {
        Ok(()) => {}
        Err(RecvTimeoutError::Timeout) => panic!("the test did not end in {BUDGET_SECS} s: the helper does not answer"),
        Err(RecvTimeoutError::Disconnected) => {
            // the body panicked: fail with its own message
            if let Err(panic) = worker.join() {
                std::panic::resume_unwind(panic);
            }
        }
    }
}

/// A temp folder holding a fake project file and a link file to its target.
struct Linked {
    // removed with everything in it when the test ends
    _dir: tempfile::TempDir,
    project: PathBuf,
    link: PathBuf,
}

impl Linked {
    fn new() -> Self {
        Self::with_link_name("fake - Fake.craftlink")
    }

    fn with_link_name(link_name: &str) -> Self {
        let dir = tempfile::tempdir().expect("a temp folder");
        let project = dir.path().join("fake.ecproj");
        std::fs::write(&project, FIRST_SAVE).expect("the fake project file");
        let link = dir.path().join(link_name);
        LinkFile::new_for(App::Effectcraft, &project, &link, TARGET, "Fake").write(&link).expect("the link file");
        Self { _dir: dir, project, link }
    }

    fn open(&self) -> SharedSource {
        match filmcraft_link::source::open_link(&self.link) {
            Ok(source) => source,
            Err(e) => panic!("{} does not open: {e}", self.link.display()),
        }
    }

    /// Saves the project the way an application does: the new file whole under another name,
    /// then moved over the old one, so the helper never reads half a file.
    fn save(&self, contents: &[u8]) {
        let fresh = self.project.with_extension("saving");
        std::fs::write(&fresh, contents).expect("the fake project file, written again");
        std::fs::rename(&fresh, &self.project).expect("the fake project file, moved into place");
    }

    /// Saves the project with no specification in it, so the helper serves the fake composition
    /// as it is (50 frames).
    fn save_first(&self) {
        self.save(FIRST_SAVE);
    }

    /// Saves the project with a specification in it that the fake helper reads: the same
    /// composition, 10 frames long. The file's length changes with it, so its stamp changes even
    /// where the file system keeps coarse times.
    fn save_shortened(&self) {
        let spec = CreateSpec { name: "Fake".to_string(), width: 64, height: 36, frame_rate: Rate { num: 25, den: 1 }, frames: 10, layers: Vec::new() };
        let json = serde_json::to_vec(&spec).expect("the specification as JSON");
        self.save(&json);
    }
}

/// Frame `number` of a source at `scale`: width, height and straight RGBA, 8 bits a channel.
fn picture(source: &dyn MediaSource, number: i64, scale: f32) -> (u32, u32, Vec<u8>) {
    let time = MediaSource::info(source).frame_rate().tick_of(number);
    let frame = match MediaSource::video_frame(source, FrameRequest { time, scale }) {
        Ok(frame) => frame,
        Err(e) => panic!("frame {number} at scale {scale}: {e}"),
    };
    (frame.width, frame.height, frame.to_rgba8())
}

/// Frame [`FRAME`] at full size once the project was saved: the first picture that is not
/// `stale`, or the stale one when a few seconds of asking bring nothing else. The source looks
/// at the project file only so often (four times a second), so a save need not show in the very
/// first request after it; how many it took is printed.
fn picture_after_save(source: &dyn MediaSource, stale: &[u8]) -> Vec<u8> {
    let started = Instant::now();
    let mut requests = 0_u32;
    loop {
        let (_, _, rgba) = picture(source, FRAME, 1.0);
        requests += 1;
        if rgba.as_slice() != stale {
            if requests > 1 {
                eprintln!("note: the save showed in request {requests} for frame {FRAME}, not in the first one");
            }
            return rgba;
        }
        if started.elapsed() > Duration::from_secs(5) {
            return rgba;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_link_file_opens_as_the_composition_it_names() {
    let Some(_helper) = fake_helper("a_link_file_opens_as_the_composition_it_names") else { return };
    within_budget(|| {
        let linked = Linked::new();
        let source = linked.open();
        let info = MediaSource::info(&*source);

        let video = info.video.as_ref().expect("a linked composition has a picture");
        assert_eq!((video.width, video.height), (64, 36));
        assert_eq!((video.frame_rate.num, video.frame_rate.den), (25, 1));
        assert!(video.has_alpha, "the composition can be transparent, and the item says so");
        // 50 frames at 25 fps
        assert!((info.duration.seconds() - 2.0).abs() < 1e-6, "duration is {} s", info.duration.seconds());

        assert!(info.has_audio(), "a linked composition with sound has an audio stream");
        let audio = info.audio().expect("the audio stream");
        assert_eq!((audio.sample_rate, audio.channels), (48_000, 2));
    });
}

#[test]
fn frames_are_the_composition_s_own_pictures() {
    let Some(_helper) = fake_helper("frames_are_the_composition_s_own_pictures") else { return };
    within_budget(|| {
        let linked = Linked::new();
        let source = linked.open();

        let (w, h, early) = picture(&*source, 3, 1.0);
        assert_eq!((w, h), (64, 36), "a full size request gives the composition's size");
        assert_eq!(early.len(), 64 * 36 * 4);

        let (_, _, late) = picture(&*source, FRAME, 1.0);
        assert!(early != late, "frames 3 and {FRAME} show the same picture");

        // asked twice, the same frame is the same picture (from the cache or from the helper)
        let (_, _, again) = picture(&*source, 3, 1.0);
        assert!(early == again, "frame 3 changed between two requests with no save in between");

        // The item says it has transparency, so its frames are asked for with it: the fake's
        // transparent picture is half see-through everywhere, its opaque one nowhere.
        assert!(early.as_chunks::<4>().0.iter().all(|pixel| pixel[3] < 255), "the frame is opaque: it was asked for without transparency");
    });
}

#[test]
fn a_scaled_request_gets_a_smaller_frame() {
    let Some(_helper) = fake_helper("a_scaled_request_gets_a_smaller_frame") else { return };
    within_budget(|| {
        let linked = Linked::new();
        let source = linked.open();

        // A frame nobody asked for at full size: a source may answer a small request with a
        // larger frame it already holds, and that is not what is tested here.
        let (w, h, rgba) = picture(&*source, 7, 0.5);
        assert!(w > 0 && h > 0);
        assert!(w < 64 && h < 36, "half scale gave {w}x{h}, as large as the composition (64x36)");
        assert_eq!(rgba.len(), w as usize * h as usize * 4, "the pixels fit the size the frame says");

        // the small frame is the same picture as the full size one, which is not answered with
        // the small one now held
        let (full_w, full_h, full) = picture(&*source, 7, 1.0);
        assert_eq!((full_w, full_h), (64, 36), "a full size request after a half size one");
        assert_eq!(rgba.get(..4), full.get(..4), "the first pixel of frame 7, half size and full size");
    });
}

#[test]
fn audio_has_the_length_asked_for() {
    let Some(_helper) = fake_helper("audio_has_the_length_asked_for") else { return };
    within_budget(|| {
        let linked = Linked::new();
        let source = linked.open();
        let read = |start: i64, frames: usize| match MediaSource::audio(&*source, start, frames, 48_000) {
            Ok(audio) => audio,
            Err(e) => panic!("{frames} audio frames from {start}: {e}"),
        };

        // from the start, from the middle, and a window that runs past the end (2 s = 96 000
        // audio frames): outside the composition there is silence, never a shorter buffer
        for (start, frames) in [(0_i64, 4_800_usize), (48_100, 1_000), (95_500, 2_000)] {
            let audio = read(start, frames);
            assert_eq!(audio.sample_rate, 48_000);
            assert_eq!(audio.channel_count(), 2);
            for (index, channel) in audio.channels.iter().enumerate() {
                assert_eq!(channel.len(), frames, "channel {index} of {frames} audio frames from {start}");
            }
        }

        // The fake's left channel climbs from 0 to 1 over every 1000 audio frames and its right
        // channel is the left one negated: each sample is at its own place, in its own channel.
        let near = |sample: f32, wanted: f32| (sample - wanted).abs() < 1e-4;
        let middle = read(48_100, 1_000);
        assert!(near(middle.channels[0][250], 0.35), "left sample 48 350 is {}", middle.channels[0][250]);
        assert!(near(middle.channels[1][250], -0.35), "right sample 48 350 is {}", middle.channels[1][250]);
        let end = read(95_500, 2_000);
        assert!(near(end.channels[0][250], 0.75), "left sample 95 750 is {}", end.channels[0][250]);
        assert!(near(end.channels[0][1_999], 0.0) && near(end.channels[1][1_999], 0.0), "past the end there is sound");
    });
}

#[test]
fn a_save_in_the_other_application_shows_in_the_next_frame() {
    let Some(_helper) = fake_helper("a_save_in_the_other_application_shows_in_the_next_frame") else { return };
    within_budget(|| {
        let linked = Linked::new();
        let source = linked.open();

        let (_, _, before) = picture(&*source, FRAME, 1.0);
        // once more, so the frame is in whatever cache the source keeps
        let (_, _, cached) = picture(&*source, FRAME, 1.0);
        assert!(before == cached, "frame {FRAME} changed with no save in between");

        // The composition is cut to 10 frames: past its end the helper shows the last one, so
        // frame 20 becomes another picture of the same size.
        linked.save_shortened();
        let after = picture_after_save(&*source, &before);
        assert!(after != before, "frame {FRAME} is still the picture from before the save: the cached frame was not dropped");

        // and a later save shows too, not only the first one: back to the full length
        linked.save_first();
        let later = picture_after_save(&*source, &after);
        assert!(later == before, "the second save did not bring frame {FRAME} back");
    });
}

#[test]
fn a_link_to_a_project_that_is_gone_does_not_open() {
    let Some(_helper) = fake_helper("a_link_to_a_project_that_is_gone_does_not_open") else { return };
    within_budget(|| {
        let linked = Linked::new();
        std::fs::remove_file(&linked.project).expect("the fake project file, removed");
        match filmcraft_link::source::open_link(&linked.link) {
            Ok(_) => panic!("a link whose project file is gone opened as if it were there"),
            Err(e) => assert!(!e.to_string().is_empty(), "the error says nothing"),
        }
    });
}

#[test]
fn a_link_file_opened_once_opens_again_from_its_name_and_bytes() {
    let Some(_helper) = fake_helper("a_link_file_opened_once_opens_again_from_its_name_and_bytes") else { return };
    within_budget(|| {
        // a name no other test uses: the opener looks a link file up by its name and its bytes
        let linked = Linked::with_link_name("by name and bytes.craftlink");
        // the media pool hands its openers a file's name and bytes, not its folder; the project
        // is found because the link file was opened from its path before
        let by_path = linked.open();
        let name = linked.link.file_name().expect("the link file has a name").to_string_lossy().into_owned();
        let bytes: Arc<[u8]> = std::fs::read(&linked.link).expect("the link file").into();

        let open = filmcraft_link::source::opener();
        let by_bytes = match open(&name, bytes.clone()) {
            Some(Ok(source)) => source,
            Some(Err(e)) => panic!("{name} does not open from its bytes: {e}"),
            None => panic!("the opener declined {name}"),
        };
        assert_eq!(MediaSource::info(&*by_bytes), MediaSource::info(&*by_path), "the same item either way");
        assert!(picture(&*by_bytes, FRAME, 1.0) == picture(&*by_path, FRAME, 1.0), "the same picture either way");

        // any other file is left to the other openers
        assert!(open("clip.mov", bytes).is_none(), "the opener took a file that is not a link file");
    });
}
