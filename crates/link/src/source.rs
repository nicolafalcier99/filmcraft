//! A linked composition or sequence as a media source.
//!
//! A `.craftlink` file names a project of the other application and one target in it (an
//! EffectCraft composition, or a FilmCraft sequence). [`open_link`] reads the link file, asks the
//! other application's helper what the project holds and returns a [`LinkedSource`]: a
//! [`MediaSource`] whose frames and audio are rendered by the helper when they are asked for.
//!
//! Every answer of the helper carries the stamp of the project file it was rendered from. Frames
//! are kept in one byte-budgeted cache for all linked items; an item's frames are dropped when an
//! answer's stamp differs from the last one, and when the project file on disk changes, so a save
//! in the other application shows without an export or a re-import.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use craft_link::{Alpha, App, AudioData, FrameData, LinkClient, LinkError, LinkFile, Stamp, TargetInfo};
use filmcraft_color::ColorInfo;
use filmcraft_frame::{AudioBuffer, VideoFrame};
use filmcraft_media::{
    AudioStreamInfo, FrameCache, FrameRequest, MediaError, MediaInfo, MediaKind, MediaSource, Opener, Result, SharedSource, VideoStreamInfo,
};
use filmcraft_time::{FrameRate, Tick};

/// Bytes of rendered frames the linked items keep, all together (about 512 MB).
pub const FRAME_CACHE_BYTES: usize = 512 << 20;

/// Deepest size level asked for: level `n` is a frame of 1/2^n of the full size. A few fixed sizes,
/// so a zooming monitor finds its frames in the cache.
const MAX_LEVEL: u32 = 3;

/// The frames of every linked item, by (source id, frame index, size level).
static CACHE: LazyLock<FrameCache<(u64, i64, u32)>> = LazyLock::new(|| FrameCache::new(FRAME_CACHE_BYTES));
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One picture request at a time, here and not only inside the client: a worker that waited its
/// turn first looks whether its job was cancelled or its frame arrived meanwhile, before it makes
/// the helper render.
static TURN: Mutex<()> = Mutex::new(());

/// Bytes of linked frames held right now.
pub fn cached_bytes() -> usize {
    CACHE.bytes()
}

/// The application this crate is built into: it links the other one's projects.
const HERE: App = App::Filmcraft;

/// Longest side of a target, and of a frame an answer may carry.
const MAX_SIDE: u32 = 16_384;
/// Highest frame rate of a target.
const MAX_FPS: f64 = 1000.0;
/// Longest target, in seconds (24 hours).
const MAX_SECONDS: f64 = 86_400.0;
/// Channels of the audio a linked item gives: stereo, whatever the target mixes to.
const OUT_CHANNELS: usize = 2;
/// Audio frames asked for in one request (about 22 s at 48 kHz), so one answer stays small.
const AUDIO_CHUNK: usize = 1 << 20;
/// How often the project file's stamp is looked at, at most.
const DISK_CHECK_EVERY: Duration = Duration::from_millis(250);
/// Largest link file read (the same limit as `LinkFile::read`).
const MAX_LINK_FILE: u64 = 64 * 1024;
/// Link file locations remembered for [`opener`].
const KNOWN_MAX: usize = 4096;

/// Where link files are, for [`opener`]: a byte opener is given a file's name and bytes but not
/// its folder, and a link file names its project relative to its own folder.
static KNOWN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// A helper's error as a media error, carrying the link error's text.
pub fn media_error(e: LinkError) -> MediaError {
    let text = e.to_string();
    match e {
        LinkError::NotFound(_) => MediaError::Offline(text),
        LinkError::Io(_) | LinkError::Timeout => MediaError::Io(text),
        LinkError::Protocol(_) | LinkError::Remote(_) => MediaError::Decode(text),
    }
}

/// What the cache of a linked item was rendered from.
struct State {
    /// Stamp of the last answer the cache follows. None right after the project file changed on
    /// disk, until the next answer.
    stamp: Option<Stamp>,
    /// Counts stamp changes. An answer asked for before the latest change, and carrying another
    /// stamp than the latest, is an old picture: it is shown but not kept.
    epoch: u64,
    /// Stamp of the project file when it was last looked at.
    disk: Option<Stamp>,
    disk_checked: Instant,
}

/// A composition (EffectCraft) or a sequence (FilmCraft) of another project, rendered live by
/// that application's helper process.
pub struct LinkedSource {
    client: Arc<LinkClient>,
    link: LinkFile,
    project: PathBuf,
    target: TargetInfo,
    rate: FrameRate,
    info: MediaInfo,
    /// This source's part of the shared frame cache.
    id: u64,
    state: Mutex<State>,
}

impl LinkedSource {
    /// Open the link file at `link_file` through the process-wide helper of its application.
    pub fn open(link_file: &Path) -> Result<Self> {
        let link = LinkFile::read(link_file).map_err(media_error)?;
        let project = link.project_path(link_file);
        check_project(&link, &project)?;
        let client = craft_link::client::shared(link.app).map_err(media_error)?;
        Self::with_client(client, link, project)
    }

    /// Open `link` through `client`; `project` is the absolute path of the project file.
    pub fn with_client(client: Arc<LinkClient>, link: LinkFile, project: PathBuf) -> Result<Self> {
        let app = link.app;
        if client.app() != app {
            return Err(MediaError::Unsupported(format!(
                "Craft Link: a helper of {} cannot serve a link to {}",
                client.app().display_name(),
                app.display_name()
            )));
        }
        // the client greets a helper when it starts it: an application without the link (an official
        // build) fails this first request with a sentence saying so
        let (stamp, targets) = client.open(&project).map_err(media_error)?;
        let Some(target) = find_target(&targets, &link) else {
            return Err(MediaError::Offline(format!(
                "{}: no {} \"{}\" in this {} project",
                project.display(),
                app.target_noun(),
                if link.name.is_empty() { &link.target } else { &link.name },
                app.display_name()
            )));
        };
        let target = target.clone();
        let rate = checked_rate(&target, app)?;
        let info = media_info(&link, &target, rate);
        let state = State { stamp: Some(stamp), epoch: 0, disk: craft_link::linkfile::stamp_of(&project), disk_checked: Instant::now() };
        Ok(Self { client, link, project, target, rate, info, id: NEXT_ID.fetch_add(1, Ordering::Relaxed), state: Mutex::new(state) })
    }

    /// The link file's contents.
    pub fn link(&self) -> &LinkFile {
        &self.link
    }

    /// Absolute path of the project the frames come from.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// The target as the project described it when the link was opened.
    pub fn target(&self) -> &TargetInfo {
        &self.target
    }

    /// Stamp of the project file the kept frames were rendered from (None right after the file
    /// changed, until the next answer).
    pub fn stamp(&self) -> Option<Stamp> {
        self.lock().stamp
    }

    /// Forget every kept frame: the next request renders anew.
    pub fn refresh(&self) {
        let mut s = self.lock();
        s.stamp = None;
        s.epoch += 1;
        self.drop_frames();
    }

    fn drop_frames(&self) {
        CACHE.retain(|k| k.0 != self.id);
    }

    /// A kept picture of `frame` at `level`, or a larger one (the renderer scales it down).
    fn kept(&self, frame: i64, level: u32) -> Option<Arc<VideoFrame>> {
        (0..=level).rev().find_map(|l| CACHE.get(&(self.id, frame, l)))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Look at the project file (at most every [`DISK_CHECK_EVERY`]): when it was saved since the
    /// last look, the kept frames are old. A file that is not there right now (it is being
    /// written) changes nothing.
    fn check_project_file(&self) {
        let mut s = self.lock();
        if s.disk_checked.elapsed() < DISK_CHECK_EVERY {
            return;
        }
        s.disk_checked = Instant::now();
        let Some(now) = craft_link::linkfile::stamp_of(&self.project) else { return };
        if s.disk != Some(now) {
            log::debug!("craft link: {} changed on disk, dropping its frames", self.project.display());
            s.disk = Some(now);
            s.stamp = None;
            s.epoch += 1;
            self.drop_frames();
        }
    }

    /// Take in an answer's stamp, and keep its frame when it is of the current project file.
    /// `asked_in` is the epoch read before the request was sent.
    fn admit(&self, stamp: Stamp, asked_in: u64, entry: Option<((i64, u32), Arc<VideoFrame>)>) {
        let mut s = self.lock();
        if s.stamp != Some(stamp) {
            if s.epoch != asked_in {
                // overtaken by a newer answer while it was on its way: an old picture, not kept
                return;
            }
            s.stamp = Some(stamp);
            s.epoch += 1;
            self.drop_frames();
        }
        if let Some(((frame, level), picture)) = entry {
            CACHE.insert((self.id, frame, level), picture);
        }
    }
}

impl Drop for LinkedSource {
    fn drop(&mut self) {
        self.drop_frames();
    }
}

impl MediaSource for LinkedSource {
    fn info(&self) -> &MediaInfo {
        &self.info
    }

    fn video_frame(&self, req: FrameRequest) -> Result<Arc<VideoFrame>> {
        let v = self.info.video.as_ref().ok_or(MediaError::NoStream("video"))?;
        // floor(time * rate); past the end the helper answers with the last frame
        let frame = self.rate.frame_at(req.time.max(Tick::ZERO));
        let level = level_of(req.scale);
        self.check_project_file();
        if let Some(kept) = self.kept(frame, level) {
            return Ok(kept);
        }
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        if filmcraft_media::cancel::cancelled() {
            return Err(MediaError::Cancelled);
        }
        if let Some(kept) = self.kept(frame, level) {
            return Ok(kept);
        }
        let asked_in = self.lock().epoch;
        let max_side = max_side_of(level, v.width, v.height);
        let data = self.client.frame(&self.project, &self.target.id, frame, max_side, true).map_err(media_error)?;
        let stamp = data.stamp;
        let picture = video_frame_of(data, self.rate.tick_of(frame))?;
        self.admit(stamp, asked_in, Some(((frame, level), picture.clone())));
        Ok(picture)
    }

    fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> Result<AudioBuffer> {
        if self.info.audio_streams.is_empty() {
            return Err(MediaError::NoStream("audio"));
        }
        if sample_rate == 0 {
            return Err(MediaError::Decode("zero requested audio sample rate".into()));
        }
        filmcraft_media::validate_audio_buffer_shape(OUT_CHANNELS, frames)?;
        let mut out = AudioBuffer::silence(sample_rate, OUT_CHANNELS, frames);
        let mut done = 0usize;
        while done < frames {
            let n = (frames - done).min(AUDIO_CHUNK);
            let at = start.saturating_add(i64::try_from(done).unwrap_or(i64::MAX));
            let asked_in = self.lock().epoch;
            let data = self.client.audio(&self.project, &self.target.id, at, u32::try_from(n).unwrap_or(u32::MAX), sample_rate).map_err(media_error)?;
            self.admit(data.stamp, asked_in, None);
            copy_stereo(&data, &mut out, done, n)?;
            done += n;
        }
        Ok(out)
    }
}

/// What a link file must name before a helper is started for it. Refused: a link to this
/// application itself (its helper would be a second FilmCraft, maybe on the project that is open
/// here, and a sequence could hold itself), a project that is not named as one of the other
/// application (`.ecproj`, its packaged `.ecprojx`; any case), and a project that is not a file
/// that is there (missing: the item is offline).
fn check_project(link: &LinkFile, project: &Path) -> Result<()> {
    let app = link.app;
    if app == HERE {
        return Err(MediaError::Unsupported(format!(
            "Craft Link: this link file names a {} {}, and {} links {} projects only",
            app.display_name(),
            app.target_noun(),
            HERE.display_name(),
            HERE.other().display_name()
        )));
    }
    let named =
        project.extension().is_some_and(|x| x.eq_ignore_ascii_case(app.project_extension()) || (app == App::Effectcraft && x.eq_ignore_ascii_case("ecprojx")));
    if !named {
        return Err(MediaError::Unsupported(format!("Craft Link: {} is not named as a project of {}", project.display(), app.display_name())));
    }
    match std::fs::metadata(project) {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err(MediaError::Unsupported(format!("Craft Link: {} is not a file", project.display()))),
        Err(e) => Err(MediaError::Offline(format!("Craft Link: the {} project {} cannot be read: {e}", app.display_name(), project.display()))),
    }
}

/// The target a link names: by id, else by name (the `target` text, then the link's own name).
fn find_target<'a>(targets: &'a [TargetInfo], link: &LinkFile) -> Option<&'a TargetInfo> {
    targets
        .iter()
        .find(|t| t.id == link.target)
        .or_else(|| targets.iter().find(|t| t.name == link.target))
        .or_else(|| targets.iter().find(|t| !link.name.is_empty() && t.name == link.name))
}

/// The target's frame rate, after checking what the helper says about the target: the numbers
/// come from another process and size the buffers and the time math here.
fn checked_rate(t: &TargetInfo, app: App) -> Result<FrameRate> {
    let refuse = |why: String| MediaError::Unsupported(format!("{} \"{}\": {why}", app.target_noun(), t.name));
    if !(1..=MAX_SIDE).contains(&t.width) || !(1..=MAX_SIDE).contains(&t.height) {
        return Err(refuse(format!("a size of {}x{} cannot be linked", t.width, t.height)));
    }
    let fps = t.frame_rate.fps();
    if t.frame_rate.num == 0 || t.frame_rate.den == 0 || fps > MAX_FPS {
        return Err(refuse(format!("a frame rate of {}/{} cannot be linked", t.frame_rate.num, t.frame_rate.den)));
    }
    if t.frames < 1 {
        return Err(refuse("it has no frames".into()));
    }
    if t.frames as f64 / fps > MAX_SECONDS {
        return Err(refuse("it is longer than 24 hours".into()));
    }
    if let Some(a) = t.audio
        && (!(8_000..=filmcraft_media::MAX_AUDIO_SAMPLE_RATE).contains(&a.sample_rate) || !(1..=8).contains(&a.channels))
    {
        return Err(refuse(format!("audio of {} Hz with {} channels cannot be linked", a.sample_rate, a.channels)));
    }
    Ok(FrameRate::new(i64::from(t.frame_rate.num), i64::from(t.frame_rate.den)))
}

fn media_info(link: &LinkFile, t: &TargetInfo, rate: FrameRate) -> MediaInfo {
    let (codec, audio_codec) = match link.app {
        App::Effectcraft => ("EffectCraft composition", "EffectCraft composition audio"),
        App::Filmcraft => ("FilmCraft sequence", "FilmCraft sequence audio"),
    };
    MediaInfo {
        name: if t.name.is_empty() { link.name.clone() } else { t.name.clone() },
        kind: MediaKind::Movie,
        duration: rate.tick_of(t.frames.max(0)),
        video: Some(VideoStreamInfo {
            width: t.width,
            height: t.height,
            frame_rate: rate,
            par: (1, 1),
            codec: codec.into(),
            pixel_format: "RGBA 8-bit".into(),
            color: ColorInfo::SRGB_FULL,
            has_alpha: t.has_alpha,
            bitrate: None,
            hdr: None,
            dolby_vision: None,
            dolby_vision_switches: false,
            color_assumed: None,
        }),
        audio_streams: t
            .audio
            .iter()
            .map(|a| AudioStreamInfo { sample_rate: a.sample_rate, channels: OUT_CHANNELS as u32, codec: audio_codec.into(), bits_per_sample: Some(32) })
            .collect(),
        container: "Craft Link".into(),
        start_timecode: None,
        drop_frame_timecode: false,
        file_size: None,
    }
}

/// The size level for `FrameRequest::scale`: the deepest level whose frame is not smaller than
/// asked (1.0 and above, and a scale that is not a number: full size).
fn level_of(scale: f32) -> u32 {
    let mut level = 0;
    while level < MAX_LEVEL && scale <= 1.0 / (1u32 << (level + 1)) as f32 {
        level += 1;
    }
    level
}

/// A size level as the link's `max_side`: 0 is full size.
fn max_side_of(level: u32, width: u32, height: u32) -> u32 {
    let longest = width.max(height);
    let side = longest.div_ceil(1 << level.min(MAX_LEVEL)).max(2);
    if level == 0 || side >= longest { 0 } else { side }
}

/// An answer's pixels as the frame the renderer reads. `PixelData::Rgba8` is straight alpha and
/// sRGB encoded: premultiplied pixels are divided by their alpha first (passed as they are, they
/// would composite with dark edges). Straight and opaque pixels are taken as they are.
fn video_frame_of(f: FrameData, pts: Tick) -> Result<Arc<VideoFrame>> {
    let want = (f.width as usize).checked_mul(f.height as usize).and_then(|n| n.checked_mul(4));
    if f.width == 0 || f.height == 0 || f.width > MAX_SIDE || f.height > MAX_SIDE || want != Some(f.rgba.len()) {
        return Err(MediaError::Decode(format!("Craft Link: a frame of {}x{} came with {} bytes", f.width, f.height, f.rgba.len())));
    }
    let mut px = f.rgba;
    if f.alpha == Alpha::Premultiplied {
        for [r, g, b, a] in px.as_chunks_mut::<4>().0 {
            let a = u32::from(*a);
            if a != 0 && a != 255 {
                for c in [r, g, b] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
    Ok(Arc::new(VideoFrame::rgba8(f.width, f.height, px).with_pts(pts)))
}

/// Copy `n` frames of an answer (interleaved, any channel count) into the stereo `out` from frame
/// `at`. Mono goes to both sides, of more channels the first two are kept; a short answer leaves
/// silence, a sample that is not a number becomes silence.
fn copy_stereo(data: &AudioData, out: &mut AudioBuffer, at: usize, n: usize) -> Result<()> {
    if data.sample_rate != out.sample_rate {
        return Err(MediaError::Decode(format!("Craft Link: audio came at {} Hz, asked for {} Hz", data.sample_rate, out.sample_rate)));
    }
    let channels = usize::from(data.channels);
    if channels == 0 {
        return Err(MediaError::Decode("Craft Link: audio came with no channels".into()));
    }
    let end = at.saturating_add(n);
    let [left, right] = out.channels.as_mut_slice() else {
        return Err(MediaError::Decode("Craft Link: the audio buffer is not stereo".into()));
    };
    let (Some(left), Some(right)) = (left.get_mut(at..end), right.get_mut(at..end)) else {
        return Err(MediaError::Decode("Craft Link: audio outside the buffer asked for".into()));
    };
    let clean = |s: f32| if s.is_finite() { s } else { 0.0 };
    for ((l, r), frame) in left.iter_mut().zip(right.iter_mut()).zip(data.samples.chunks_exact(channels)) {
        let first = frame.first().copied().map_or(0.0, clean);
        *l = first;
        *r = frame.get(1).copied().map_or(first, clean);
    }
    Ok(())
}

/// Open a `.craftlink` file as a media source.
///
/// Reads the link file, starts (or reuses) the helper of the application it names, opens the
/// project there and finds the target by id, then by name. Fails with a [`MediaError`] carrying
/// the link error's text when the other application, the project or the target is not found.
pub fn open_link(link_file: &Path) -> Result<SharedSource> {
    let source = LinkedSource::open(link_file)?;
    remember_link_file(link_file);
    Ok(Arc::new(source))
}

/// [`open_link`] for an opener that is given the whole path: `None` when `path` is not a link
/// file (by extension, any case).
pub fn open_link_path(path: &str) -> Option<Result<SharedSource>> {
    let path = Path::new(path);
    craft_link::linkfile::is_link_file(path).then(|| open_link(path))
}

/// Tell [`opener`] where a link file is. A byte opener sees a file's name and bytes only, while a
/// link file names its project relative to its own folder: call this with the full path before a
/// link file is opened through the byte openers (import, project load, relink).
pub fn remember_link_file(link_file: &Path) {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known.retain(|p| p != link_file);
    if known.len() >= KNOWN_MAX {
        known.remove(0);
    }
    known.push(link_file.to_path_buf());
}

/// The opener for the media pool: takes files named `*.craftlink`, declines every other file.
///
/// It finds the link file's folder through [`remember_link_file`] (a remembered path with this
/// name and exactly these bytes). A link file whose place was never told is refused with a
/// sentence, it is not guessed at.
pub fn opener() -> Opener {
    open_link_bytes
}

fn open_link_bytes(name: &str, bytes: Arc<[u8]>) -> Option<Result<SharedSource>> {
    if !craft_link::linkfile::is_link_file(Path::new(name)) {
        return None;
    }
    let candidates: Vec<PathBuf> = {
        let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        known.iter().rev().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == name)).cloned().collect()
    };
    for path in candidates {
        let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_LINK_FILE);
        if small && std::fs::read(&path).is_ok_and(|on_disk| on_disk[..] == bytes[..]) {
            return Some(open_link(&path));
        }
    }
    Some(Err(MediaError::Unsupported(format!(
        "{name}: Craft Link: the folder of this link file is not known here, so its project cannot be found; import it with File > Craft Link"
    ))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_link::{AudioInfo, Rate};

    fn target() -> TargetInfo {
        TargetInfo {
            id: "12".into(),
            name: "Intro".into(),
            width: 1920,
            height: 1080,
            frame_rate: Rate { num: 30000, den: 1001 },
            frames: 300,
            has_alpha: true,
            audio: Some(AudioInfo { sample_rate: 48_000, channels: 2 }),
        }
    }

    fn link(target: &str, name: &str) -> LinkFile {
        LinkFile { craft_link: 1, app: App::Effectcraft, project: "intro.ecproj".into(), target: target.into(), name: name.into() }
    }

    fn frame(alpha: Alpha, rgba: Vec<u8>) -> FrameData {
        FrameData { stamp: Stamp::default(), width: 2, height: 1, alpha, rgba }
    }

    #[test]
    fn source_can_be_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<LinkedSource>();
    }

    #[test]
    fn target_is_found_by_id_before_name() {
        let mut by_name = target();
        by_name.id = "7".into();
        by_name.name = "12".into();
        let targets = [by_name, target()];
        assert_eq!(find_target(&targets, &link("12", "")).map(|t| t.id.as_str()), Some("12"));
        assert_eq!(find_target(&targets, &link("Intro", "")).map(|t| t.id.as_str()), Some("12"));
        // the id is gone (the composition was made again): the link's name still finds it
        assert_eq!(find_target(&targets, &link("99", "Intro")).map(|t| t.id.as_str()), Some("12"));
        assert!(find_target(&targets, &link("99", "")).is_none());
    }

    #[test]
    fn a_link_to_this_application_or_to_no_project_is_refused_before_a_helper_starts() {
        let gone = Path::new("/craft-link-no-such-folder-5c1e/intro.ecproj");
        // a project file that is not there: the item is offline, not unsupported
        assert!(matches!(check_project(&link("12", ""), gone), Err(MediaError::Offline(_))));
        // a link file can name anything: only a project of the other application is opened
        assert!(matches!(check_project(&link("12", ""), Path::new("/Applications/Calculator.app")), Err(MediaError::Unsupported(_))));
        let mut own = link("3", "");
        own.app = App::Filmcraft;
        assert!(matches!(check_project(&own, Path::new("/craft-link-no-such-folder-5c1e/film.fcproj")), Err(MediaError::Unsupported(_))));
    }

    #[test]
    fn info_describes_a_movie_with_alpha_and_stereo_sound() {
        let t = target();
        let rate = checked_rate(&t, App::Effectcraft).unwrap();
        let info = media_info(&link("12", "Intro"), &t, rate);
        assert_eq!(info.kind, MediaKind::Movie);
        let v = info.video.as_ref().unwrap();
        assert!(v.has_alpha);
        assert_eq!((v.width, v.height), (1920, 1080));
        assert_eq!(info.audio().map(|a| a.channels), Some(2));
        // 300 frames: the last frame starts inside the duration, frame 300 is not in it
        assert_eq!(rate.frame_at(Tick(info.duration.0 - 1)), 299);
        let mut silent = t.clone();
        silent.audio = None;
        assert!(!media_info(&link("12", ""), &silent, rate).has_audio());
    }

    #[test]
    fn hostile_targets_are_refused() {
        let ok = target();
        assert!(checked_rate(&ok, App::Effectcraft).is_ok());
        let cases: [fn(&mut TargetInfo); 7] = [
            |t: &mut TargetInfo| t.width = 0,
            |t: &mut TargetInfo| t.height = u32::MAX,
            |t: &mut TargetInfo| t.frame_rate.den = 0,
            |t: &mut TargetInfo| t.frame_rate.num = 0,
            |t: &mut TargetInfo| t.frames = 0,
            |t: &mut TargetInfo| t.frames = i64::MAX,
            |t: &mut TargetInfo| t.audio = Some(AudioInfo { sample_rate: 0, channels: 2 }),
        ];
        for (i, change) in cases.iter().enumerate() {
            let mut t = target();
            change(&mut t);
            assert!(checked_rate(&t, App::Effectcraft).is_err(), "case {i}");
        }
    }

    #[test]
    fn scale_becomes_a_longest_side_never_smaller_than_asked() {
        for full in [1.0f32, 2.0, f32::NAN, 0.75] {
            assert_eq!(max_side_of(level_of(full), 1920, 1080), 0, "{full}");
        }
        for scale in [0.01f32, 0.1, 0.125, 0.2, 0.25, 0.3, 0.5] {
            let side = max_side_of(level_of(scale), 1920, 1080);
            assert!(side as f32 >= 1920.0 * scale, "{scale}: {side}");
            assert!(side < 1920, "{scale}: {side}");
        }
        assert!(max_side_of(level_of(0.25), 1920, 1080) < max_side_of(level_of(0.5), 1920, 1080));
        // a tiny target is asked for whole, not for a frame of one pixel
        assert_eq!(max_side_of(3, 2, 2), 0);
    }

    #[test]
    fn premultiplied_pixels_become_straight() {
        // half-transparent mid grey, premultiplied: straight is about twice as bright
        let f = video_frame_of(frame(Alpha::Premultiplied, vec![64, 64, 64, 128, 10, 20, 30, 255]), Tick::ZERO).unwrap();
        let px = f.to_rgba8();
        assert!(px[0] > 120 && px[0] < 135, "{}", px[0]);
        assert_eq!(px[3], 128);
        assert_eq!(&px[4..8], &[10, 20, 30, 255]);
        // straight pixels are not touched
        let same = vec![64, 64, 64, 128, 10, 20, 30, 255];
        assert_eq!(video_frame_of(frame(Alpha::Straight, same.clone()), Tick::ZERO).unwrap().to_rgba8(), same);
    }

    #[test]
    fn a_frame_with_the_wrong_number_of_bytes_is_an_error() {
        assert!(video_frame_of(frame(Alpha::Opaque, vec![0; 7]), Tick::ZERO).is_err());
        assert!(video_frame_of(frame(Alpha::Opaque, vec![0; 12]), Tick::ZERO).is_err());
        let mut empty = frame(Alpha::Opaque, Vec::new());
        empty.width = 0;
        assert!(video_frame_of(empty, Tick::ZERO).is_err());
    }

    #[test]
    fn audio_is_split_into_two_channels() {
        let data = |channels: u16, samples: Vec<f32>| AudioData { stamp: Stamp::default(), sample_rate: 48_000, channels, frames: 2, samples };
        let mut out = AudioBuffer::silence(48_000, 2, 4);
        copy_stereo(&data(2, vec![0.1, 0.2, 0.3, 0.4]), &mut out, 1, 2).unwrap();
        assert_eq!(out.channels, vec![vec![0.0, 0.1, 0.3, 0.0], vec![0.0, 0.2, 0.4, 0.0]]);
        // mono goes to both sides; a short answer and a sample that is not a number are silence
        let mut out = AudioBuffer::silence(48_000, 2, 3);
        copy_stereo(&data(1, vec![0.5, f32::NAN]), &mut out, 0, 3).unwrap();
        assert_eq!(out.channels, vec![vec![0.5, 0.0, 0.0], vec![0.5, 0.0, 0.0]]);
        // another rate than asked for, or a place outside the buffer, is an error
        let mut other = AudioBuffer::silence(44_100, 2, 2);
        assert!(copy_stereo(&data(2, vec![0.0; 4]), &mut other, 0, 2).is_err());
        let mut small = AudioBuffer::silence(48_000, 2, 2);
        assert!(copy_stereo(&data(2, vec![0.0; 4]), &mut small, 1, 2).is_err());
    }

    #[test]
    fn link_errors_keep_their_text() {
        let e = media_error(LinkError::NotFound("EffectCraft Patched is not installed".into()));
        assert!(matches!(e, MediaError::Offline(_)));
        assert!(e.to_string().contains("EffectCraft Patched is not installed"));
        assert!(media_error(LinkError::Remote("no composition 12".into())).to_string().contains("no composition 12"));
    }

    #[test]
    fn opener_declines_other_files_and_refuses_a_link_file_it_cannot_place() {
        let bytes: Arc<[u8]> = Arc::from(&b"{}"[..]);
        assert!(opener()("clip.mov", bytes.clone()).is_none());
        // never told where this file is: an error with a sentence, no helper is started
        let refused = opener()("never-remembered-7f3a.craftlink", bytes);
        assert!(matches!(refused, Some(Err(MediaError::Unsupported(_)))));
    }
}
