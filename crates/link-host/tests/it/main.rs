//! Integration tests of `filmcraft-link-host` through `FilmCraftHost`, the way the helper
//! `FilmCraft --link-serve` uses it (one binary, rule 30).
//!
//! Each test makes a small project in a temporary folder with the engine's own commands (a
//! sequence holding Bars and Tone), saves it as a `.fcproj`, and asks the host for what
//! EffectCraft asks for: the list of sequences, frames, audio. The checks are relations between
//! the answers and the project (sizes, lengths, stamps), not pixel or sample values.
//!
//! The session that makes the project is `Session::default()`: no auto-save, no recovery journal,
//! no settings folder, so whatever appears beside the project file comes from the host.

use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use craft_link::framing::{read_response, write_request};
use craft_link::proto::PROTOCOL;
use craft_link::server::serve;
use craft_link::{App, LinkHost, Op, Reply, Request, Stamp, TargetInfo};
use filmcraft_engine::Session;
use filmcraft_link_host::host::FilmCraftHost;
use serde_json::json;

const SEQUENCE_NAME: &str = "Link Test";
const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FPS: u32 = 25;
const CLIP_SECONDS: f64 = 2.0;
/// A name and an id no sequence of the project has.
const NO_SUCH_TARGET: &str = "no-such-sequence";

/// A saved project with one sequence (`SEQUENCE_NAME`, `WIDTH` x `HEIGHT` at `FPS`) holding
/// `CLIP_SECONDS` of Bars and Tone from its start, picture on V1 and sound on A1.
struct Fixture {
    /// Removed with everything in it when the fixture is dropped.
    dir: tempfile::TempDir,
    path: PathBuf,
    /// The session the project was made in: it stays open, as the FilmCraft window does.
    session: Session,
    /// The sequence's id in the project file.
    sequence: u64,
}

impl Fixture {
    fn folder(&self) -> &Path {
        self.dir.path()
    }

    fn file_len(&self) -> u64 {
        std::fs::metadata(&self.path).unwrap().len()
    }
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("link.fcproj");
    let mut session = Session::default();
    session.execute("file.newSequence", json!({"name": SEQUENCE_NAME, "width": WIDTH, "height": HEIGHT, "fps": FPS, "sampleRate": 48000})).unwrap();
    let sequence = session.state.active_sequence.unwrap().0;
    let bars = session.execute("file.newBarsAndTone", json!({"seconds": CLIP_SECONDS})).unwrap()["item"].as_u64().unwrap();
    session.execute("timeline.place", json!({"item": bars, "track": "V1", "audioTrack": "A1", "seconds": 0.0})).unwrap();
    session.execute("file.saveAs", json!({"path": path.to_string_lossy()})).unwrap();
    Fixture { dir, path, session, sequence }
}

/// Changes the picture (a red matte on V2, above the bars, from the sequence's start) and saves
/// the project to the same file again, as File > Save does in the FilmCraft window.
fn save_with_a_matte_on_top(fx: &mut Fixture) {
    let matte = fx.session.execute("file.newColorMatte", json!({"color": "#ff0000", "seconds": CLIP_SECONDS})).unwrap()["item"].as_u64().unwrap();
    fx.session.execute("timeline.place", json!({"item": matte, "track": "V2", "audio": false, "seconds": 0.0})).unwrap();
    fx.session.execute("file.save", json!({})).unwrap();
}

/// Opens the fixture's project through the host: the stamp and the fixture's sequence.
fn open(host: &mut FilmCraftHost, fx: &Fixture) -> (Stamp, TargetInfo) {
    let (stamp, targets) = host.open(&fx.path).unwrap();
    let target = targets.iter().find(|t| t.name == SEQUENCE_NAME).unwrap_or_else(|| panic!("no sequence {SEQUENCE_NAME:?} in {targets:?}")).clone();
    (stamp, target)
}

/// The names of everything in `folder`, hidden files included.
fn names_in(folder: &Path) -> BTreeSet<String> {
    std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

fn bytes_of(width: u32, height: u32) -> usize {
    width as usize * height as usize * 4
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |max, s| s.abs().max(max))
}

#[test]
fn open_lists_the_sequence_with_its_size_and_rate() {
    let fx = fixture();
    let mut host = FilmCraftHost::new();
    assert_eq!(host.app(), App::Filmcraft);
    assert!(!host.version().is_empty());

    let (stamp, targets) = host.open(&fx.path).unwrap();
    assert_eq!(targets.len(), fx.session.project.sequences().count(), "every sequence of the project and nothing else: {targets:?}");
    let ids: BTreeSet<&str> = targets.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids.len(), targets.len(), "ids tell the targets apart: {targets:?}");

    let (_, target) = open(&mut host, &fx);
    assert_eq!(target.id, fx.sequence.to_string(), "the id is the sequence's id in the project file, as text");
    assert_eq!((target.width, target.height), (WIDTH, HEIGHT));
    assert!(target.frame_rate.den > 0, "{:?}", target.frame_rate);
    assert_eq!(u64::from(target.frame_rate.num), u64::from(FPS) * u64::from(target.frame_rate.den), "{:?}", target.frame_rate);
    let fps = target.frame_rate.fps();
    let seconds = target.frames as f64 / fps;
    assert!((seconds - CLIP_SECONDS).abs() <= 1.0 / fps + 1e-9, "{} frames at {fps} fps for {CLIP_SECONDS} s of footage", target.frames);
    let audio = target.audio.expect("a sequence with sound on A1 has audio");
    assert!(audio.sample_rate > 0 && audio.channels > 0, "{audio:?}");

    // The stamp is that of the file on disk.
    assert_eq!(stamp.size, fx.file_len());
    assert!(stamp.mtime_ns > 0);
    // Nothing was saved in between: the same stamp and the same list.
    let (again, same_targets) = host.open(&fx.path).unwrap();
    assert_eq!(again, stamp);
    assert_eq!(same_targets, targets);
}

#[test]
fn a_frame_has_four_bytes_a_pixel_at_the_sequence_size() {
    let fx = fixture();
    let mut host = FilmCraftHost::new();
    let (stamp, target) = open(&mut host, &fx);

    let first = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    assert_eq!((first.width, first.height), (target.width, target.height), "max_side 0 is full size");
    assert_eq!(first.rgba.len(), bytes_of(first.width, first.height));
    assert_eq!(first.stamp, stamp);
    assert!(first.rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255), "a frame that is not asked transparent is opaque");
    let corner = &first.rgba[..4];
    assert!(first.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel != corner), "colour bars are more than one colour: the picture was drawn");

    // A frame before 0 is the first frame, a frame past the end is the last one.
    let before = host.frame(&fx.path, &target.id, -5, 0, false).unwrap();
    assert_eq!((before.width, before.height), (first.width, first.height));
    assert!(before.rgba == first.rgba, "frame -5 is not the first frame");
    let last = host.frame(&fx.path, &target.id, target.frames - 1, 0, false).unwrap();
    let past = host.frame(&fx.path, &target.id, target.frames + 100, 0, false).unwrap();
    assert_eq!(past.rgba.len(), bytes_of(target.width, target.height));
    assert!(past.rgba == last.rgba, "a frame past the end is not the last frame");
}

#[test]
fn max_side_halves_the_frame() {
    let fx = fixture();
    let mut host = FilmCraftHost::new();
    let (_, target) = open(&mut host, &fx);
    let full = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    let long_side = full.width.max(full.height);

    let max_side = long_side / 2;
    let half = host.frame(&fx.path, &target.id, 0, max_side, false).unwrap();
    assert!(half.width > 0 && half.height > 0);
    assert!(half.width.max(half.height) <= max_side, "{}x{} for max_side {max_side}", half.width, half.height);
    assert!(half.width.max(half.height) > max_side / 2, "{}x{} is smaller than max_side {max_side} asks for", half.width, half.height);
    assert_eq!(half.rgba.len(), bytes_of(half.width, half.height));
    assert!(half.rgba.len() < full.rgba.len());
    // The shape of the picture is kept, to the rounding of one pixel.
    let skew = i64::from(half.width) * i64::from(full.height) - i64::from(half.height) * i64::from(full.width);
    assert!(skew.abs() <= i64::from(long_side), "{}x{} is not the shape of {}x{}", half.width, half.height, full.width, full.height);
    assert_eq!(half.stamp, full.stamp);

    // A limit above the sequence's size does not enlarge the frame.
    let roomy = host.frame(&fx.path, &target.id, 0, long_side * 4, false).unwrap();
    assert!(roomy.width <= full.width && roomy.height <= full.height, "{}x{} from a {}x{} sequence", roomy.width, roomy.height, full.width, full.height);
    assert_eq!(roomy.rgba.len(), bytes_of(roomy.width, roomy.height));
}

#[test]
fn a_saved_change_shows_in_the_next_frame_with_a_new_stamp() {
    let mut fx = fixture();
    let mut host = FilmCraftHost::new();
    let (stamp, target) = open(&mut host, &fx);
    let before = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    assert_eq!(before.stamp, stamp);

    save_with_a_matte_on_top(&mut fx);

    // No `open` in between: the host sees by itself that the file was saved.
    let after = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    assert_ne!(after.stamp, before.stamp, "a frame after a save carries the new file's stamp");
    assert_eq!(after.stamp.size, fx.file_len());
    assert_eq!((after.width, after.height), (before.width, before.height));
    assert!(after.rgba != before.rgba, "the frame after the save still shows the picture from before it");

    // Audio and a new `open` speak of the same file, and the sequence kept its id.
    let sound = host.audio(&fx.path, &target.id, 0, 480, 48_000).unwrap();
    assert_eq!(sound.stamp, after.stamp);
    let (reopened, same_target) = open(&mut host, &fx);
    assert_eq!(reopened, after.stamp);
    assert_eq!(same_target.id, target.id, "an id is stable across saves");
}

#[test]
fn audio_has_the_length_asked_for() {
    let fx = fixture();
    let mut host = FilmCraftHost::new();
    let (stamp, target) = open(&mut host, &fx);
    let info = target.audio.expect("a sequence with sound on A1 has audio");

    // At the sequence's own rate and at others: the answer is at the rate asked for.
    for rate in [info.sample_rate, 44_100, 22_050] {
        let frames = rate / 10;
        let inside = host.audio(&fx.path, &target.id, 0, frames, rate).unwrap();
        assert_eq!(inside.sample_rate, rate);
        assert_eq!(inside.frames, frames);
        assert_eq!(inside.channels, info.channels);
        assert_eq!(inside.samples.len(), frames as usize * usize::from(inside.channels), "at {rate} Hz");
        assert_eq!(inside.stamp, stamp);
        assert!(inside.samples.iter().all(|s| s.is_finite()), "at {rate} Hz");
        let loudest = peak(&inside.samples);
        assert!(loudest > 0.001, "the tone of Bars and Tone is not heard at {rate} Hz (peak {loudest})");
        assert!(loudest <= 1.0, "the mix at {rate} Hz is past full scale (peak {loudest})");

        // Outside the sequence it is silence of the same length: well before 0 and well past the end.
        let past_end = ((target.frames + 1000) as f64 / target.frame_rate.fps() * f64::from(rate)) as i64;
        for start in [-4 * i64::from(frames), past_end] {
            let outside = host.audio(&fx.path, &target.id, start, frames, rate).unwrap();
            assert_eq!(outside.frames, frames);
            assert_eq!(outside.samples.len(), frames as usize * usize::from(outside.channels), "from sample {start} at {rate} Hz");
            assert!(peak(&outside.samples) < 1e-6, "sound from sample {start} at {rate} Hz, outside the sequence");
        }
    }
}

#[test]
fn an_unknown_target_is_an_error_and_the_host_goes_on() {
    let fx = fixture();
    let mut host = FilmCraftHost::new();
    let (stamp, target) = open(&mut host, &fx);

    let no_frame = host.frame(&fx.path, NO_SUCH_TARGET, 0, 0, false).unwrap_err();
    assert!(!no_frame.to_string().is_empty());
    let no_sound = host.audio(&fx.path, NO_SUCH_TARGET, 0, 480, 48_000).unwrap_err();
    assert!(!no_sound.to_string().is_empty());

    // The host still answers for the sequence that is there, by its id and by its name.
    let by_id = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    assert_eq!(by_id.rgba.len(), bytes_of(target.width, target.height));
    assert_eq!(by_id.stamp, stamp);
    let by_name = host.frame(&fx.path, SEQUENCE_NAME, 0, 0, false).unwrap();
    assert_eq!((by_name.width, by_name.height), (by_id.width, by_id.height));
    assert!(by_name.rgba == by_id.rgba, "the name reaches another picture than the id");
    let sound = host.audio(&fx.path, &target.id, 0, 480, 48_000).unwrap();
    assert_eq!(sound.samples.len(), 480 * usize::from(sound.channels));

    // Closing the project is not the end of it either: the next request reads it again.
    host.close(&fx.path);
    let again = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    assert_eq!(again.stamp, stamp);
    assert!(again.rgba == by_id.rgba);
}

#[test]
fn over_the_pipes_an_error_is_one_answer_and_the_loop_goes_on() {
    let fx = fixture();
    let project = fx.path.to_string_lossy().into_owned();
    let frame_of = |target: &str| Op::Frame { project: project.clone(), target: target.to_owned(), frame: 0, max_side: 0, transparent: false };
    let ops =
        [Op::Hello, Op::Open { project: project.clone() }, frame_of(NO_SUCH_TARGET), frame_of(SEQUENCE_NAME), Op::Close { project: project.clone() }, Op::Quit];
    let asked = ops.len() as u64;
    let mut input: Vec<u8> = Vec::new();
    for (id, op) in (1u64..).zip(ops) {
        write_request(&mut input, &Request { id, op }).unwrap();
    }

    let mut host = FilmCraftHost::new();
    let mut output: Vec<u8> = Vec::new();
    serve(&mut host, Cursor::new(input), &mut output).unwrap();

    let mut answers = Cursor::new(output);
    let mut replies = Vec::new();
    for id in 1..=asked {
        let (response, payload) = read_response(&mut answers).unwrap();
        assert_eq!(response.id, id, "{response:?}");
        assert_eq!(response.bytes, payload.len() as u64, "{response:?}");
        replies.push((response.reply, payload));
    }
    assert_eq!(answers.position(), answers.get_ref().len() as u64, "nothing but the answers on the output");

    let Reply::Hello { protocol, app, version } = &replies[0].0 else { panic!("not an answer to hello: {:?}", replies[0].0) };
    assert_eq!((*protocol, *app), (PROTOCOL, App::Filmcraft));
    assert!(!version.is_empty());
    let Reply::Opened { stamp: opened, targets } = &replies[1].0 else { panic!("not an answer to open: {:?}", replies[1].0) };
    assert!(targets.iter().any(|t| t.name == SEQUENCE_NAME && t.id == fx.sequence.to_string()), "{targets:?}");
    assert!(matches!(&replies[2].0, Reply::Error { message } if !message.is_empty()), "{:?}", replies[2].0);
    assert!(replies[2].1.is_empty(), "an error has no payload");
    let Reply::Frame { stamp, width, height, .. } = &replies[3].0 else { panic!("no frame after the error: {:?}", replies[3].0) };
    assert_eq!(replies[3].1.len(), bytes_of(*width, *height));
    assert_eq!((*width, *height), (WIDTH, HEIGHT));
    assert_eq!(stamp, opened);
    assert!(matches!(replies[4].0, Reply::Closed), "{:?}", replies[4].0);
    assert!(matches!(replies[5].0, Reply::Bye), "{:?}", replies[5].0);
}

#[test]
fn the_project_is_only_read_and_nothing_appears_beside_it() {
    let fx = fixture();
    let names = names_in(fx.folder());
    let bytes = std::fs::read(&fx.path).unwrap();
    let modified = std::fs::metadata(&fx.path).unwrap().modified().unwrap();
    {
        let mut host = FilmCraftHost::new();
        let (_, target) = open(&mut host, &fx);
        host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
        host.frame(&fx.path, &target.id, 1, 64, true).unwrap();
        host.audio(&fx.path, &target.id, 0, 4800, 48_000).unwrap();
        // While the project is open over the link: no lock file, no journal, no auto-save folder, no previews.
        let now = names_in(fx.folder());
        let added: Vec<&String> = now.difference(&names).collect();
        assert!(added.is_empty(), "the host wrote beside the project while it was open: {added:?}");
        host.close(&fx.path);
    }
    // After the project was closed and the host is gone.
    let now = names_in(fx.folder());
    let added: Vec<&String> = now.difference(&names).collect();
    assert!(added.is_empty(), "the host left files beside the project: {added:?}");
    assert_eq!(now, names, "the host removed or renamed a file beside the project");
    assert!(std::fs::read(&fx.path).unwrap() == bytes, "the host changed the project file");
    assert_eq!(std::fs::metadata(&fx.path).unwrap().modified().unwrap(), modified, "the host wrote the project file again");
}

#[test]
fn a_half_written_project_keeps_the_last_good_one() {
    let fx = fixture();
    let mut host = FilmCraftHost::new();
    let (_, target) = open(&mut host, &fx);
    let good = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();

    // A save caught half way: the file is there and cannot be read as a project. After its
    // retries (up to 2 s) the host answers from the project it has, with that project's stamp.
    let bytes = std::fs::read(&fx.path).unwrap();
    std::fs::write(&fx.path, &bytes[..bytes.len() / 2]).unwrap();
    let kept = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    assert_eq!(kept.stamp, good.stamp, "an answer made from the last good project carries its stamp");
    assert!(kept.rgba == good.rgba);
    let sound = host.audio(&fx.path, &target.id, 0, 480, 48_000).unwrap();
    assert_eq!(sound.stamp, good.stamp);

    // The save ends: the file is whole again and newer, and the next answer is made from it.
    std::fs::write(&fx.path, &bytes).unwrap();
    let fresh = host.frame(&fx.path, &target.id, 0, 0, false).unwrap();
    assert_ne!(fresh.stamp, good.stamp, "the whole file was written after the one the first frame came from");
    assert_eq!(fresh.stamp.size, fx.file_len());
    assert_eq!(fresh.rgba.len(), good.rgba.len());
}
