//! One picture of a sequence, for a link: the program picture as Export Frame renders it.
//!
//! [`frame`] answers `Op::Frame`. The picture is the one `file.exportFrame` writes for the Program
//! monitor, as [`filmcraft_engine::render::plan::render_whole_frame`] draws it: the CPU reference
//! compositor, every effect on, captions drawn, the chroma of video read as the GPU compositor's
//! shader reads it (in an HDR or wide-gamut sequence, the nearest sample), from full-resolution
//! media, never proxies. An export without a GPU renderer takes the nearest chroma sample, so it
//! can differ a little from this picture at colour edges. A smaller picture is rendered at a
//! smaller scale, as an export to a smaller frame is (`RenderOptions::scale`); it is never
//! enlarged. A picture with a side over [`MAX_LINK_SIDE`] is refused before it is rendered.
//!
//! The compositor's picture is premultiplied linear light. A link carries sRGB, 8 bits a channel:
//! - `transparent`: [`filmcraft_engine::render::Image::to_rgba8`], colour NOT multiplied by alpha
//!   ([`Alpha::Straight`]). A sequence has no background of its own: where no clip covers the
//!   frame it is transparent. A frame whose every pixel is covered is reported [`Alpha::Opaque`].
//! - not `transparent`: the picture over black, as the Program monitor shows it
//!   ([`filmcraft_engine::render::render_sequence_rgba8`]), every alpha 255 ([`Alpha::Opaque`]).

use craft_link::{Alpha, FrameData, LinkError, Stamp};
use filmcraft_engine::media_pool::PoolProvider;
use filmcraft_engine::project::{ItemId, Project, Sequence};
use filmcraft_engine::render::{RenderOptions, SourceProvider};

use crate::project_cache::Loaded;

/// Whether the sequence's visible caption tracks are drawn into the picture. On, as in the Program
/// monitor and Export Frame (an export burns them in only when asked to).
pub const CAPTIONS: bool = true;

/// Frame `frame` (counted from 0 at the sequence's frame rate) of the sequence `target` names (its
/// id, or its name), as RGBA with 8 bits a channel, rows from the top. With `max_side` not 0 the
/// longest side is at most that many pixels. A frame before 0 or past the end is the first or the
/// last frame.
pub fn frame(loaded: &mut Loaded, target: &str, frame: i64, max_side: u32, transparent: bool) -> Result<FrameData, LinkError> {
    let session = &loaded.session;
    let id = crate::targets::resolve(session, target)?;
    let project: &Project = &session.project;
    // full-resolution media, never proxies: what Export Frame and an export of the sequence read
    let sources = session.media.full_res_provider(session.project.clone(), session.services.clone());
    render_watched(project, id, sources, loaded.stamp, Ask { frame, max_side, transparent })
}

/// [`render_frame`] from the pool, failing when a linked composition could not be read: the
/// renderer draws nothing for it, and the other application would keep that picture as right.
fn render_watched(project: &Project, id: ItemId, sources: PoolProvider, stamp: Stamp, ask: Ask) -> Result<FrameData, LinkError> {
    let sources = sources.stop_on_failed_links(Default::default());
    let rendered = render_frame(project, id, &sources, stamp, ask);
    match sources.link_failure() {
        Some(why) => Err(LinkError::Remote(format!("FilmCraft: {why}"))),
        None => rendered,
    }
}

/// The picture a request asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    /// Counted from 0 at the sequence's frame rate.
    pub frame: i64,
    /// 0 is full size, else the most pixels the longest side may have.
    pub max_side: u32,
    /// Keep the transparency (straight alpha) instead of drawing the picture over black.
    pub transparent: bool,
}

/// [`frame`] over the parts it needs: the picture of the sequence `id` of `project` that `ask`
/// names, read from `sources`, stamped with `stamp`.
pub fn render_frame(project: &Project, id: ItemId, sources: &dyn SourceProvider, stamp: Stamp, ask: Ask) -> Result<FrameData, LinkError> {
    let seq = project.sequence(id).ok_or_else(|| LinkError::Remote(format!("FilmCraft: item {} is not a sequence of this project", id.0)))?;
    let scale = render_scale(seq, ask.max_side)?;
    // the frame is brought into the sequence before it becomes a time
    let time = seq.settings.frame_rate.tick_of(frame_in_range(ask.frame, crate::targets::frame_count(seq)));
    // the video read as `plan::render_whole_frame`, which draws Export Frame's picture, reads it
    let opts = RenderOptions { scale, captions: CAPTIONS, smooth_chroma: seq.settings.color.is_plain(), ..Default::default() };
    if ask.transparent {
        let image = guarded(|| filmcraft_engine::render::render_sequence(project, id, time, opts, sources))?;
        let rgba = image.to_rgba8();
        let alpha = alpha_of(&rgba);
        frame_data(stamp, (image.w, image.h), alpha, rgba, ask.max_side)
    } else {
        let (w, h, mut rgba) = guarded(|| filmcraft_engine::render::render_sequence_rgba8(project, id, time, opts, sources))?;
        // The colour bytes are the picture over black; the fourth byte still says where the
        // picture was transparent. An opaque frame says 255 everywhere.
        for [_, _, _, a] in rgba.as_chunks_mut::<4>().0.iter_mut() {
            *a = 255;
        }
        frame_data(stamp, (w, h), Alpha::Opaque, rgba, ask.max_side)
    }
}

/// Run the renderer. A panic inside it (a project file can hold what the compositor never met)
/// becomes the error of this request instead of the end of the helper, as a command that panics
/// is an error in the editor (`Session::execute`).
fn guarded<T>(render: impl FnOnce() -> T) -> Result<T, LinkError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
        .map_err(|_| LinkError::Remote("FilmCraft: could not render the frame: the renderer failed on it".to_owned()))
}

/// `frame` brought into a sequence of `count` frames: before 0 is the first frame, past the end is
/// the last. A sequence with no frames has only frame 0 (an empty picture).
fn frame_in_range(frame: i64, count: i64) -> i64 {
    frame.clamp(0, count.saturating_sub(1).max(0))
}

/// The longest side of a picture a link carries: what a client accepts of a target. FilmCraft's own
/// limit for a sequence is twice that (wide panoramas); such a sequence is served smaller only.
pub const MAX_LINK_SIDE: usize = 16_384;

/// The scale `seq` is rendered at so that its longest side is at most `max_side` pixels (0: full
/// size). Never above 1: a link does not enlarge a picture. Refuses, before anything is allocated
/// (a damaged or hostile project file), a sequence whose frame size is outside FilmCraft's limits
/// and a picture with a side over [`MAX_LINK_SIDE`]; inside them a frame is at most 1 GiB of RGBA,
/// below the link's payload limit.
fn render_scale(seq: &Sequence, max_side: u32) -> Result<f32, LinkError> {
    let (w, h) = (seq.settings.width, seq.settings.height);
    filmcraft_engine::project::validate_frame_size(w, h).map_err(|e| LinkError::Remote(format!("FilmCraft: cannot render a {w}x{h} sequence: {e}")))?;
    let scale = scale_within(seq, max_side);
    let (out_w, out_h) = filmcraft_engine::render::output_size(seq, scale);
    if out_w.max(out_h) > MAX_LINK_SIDE {
        return Err(LinkError::Remote(format!(
            "FilmCraft: cannot render the frame: a {out_w}x{out_h} picture is too large for a link (at most {MAX_LINK_SIDE} pixels a side)"
        )));
    }
    Ok(scale)
}

/// [`render_scale`] for a sequence whose frame size is inside FilmCraft's limits.
fn scale_within(seq: &Sequence, max_side: u32) -> f32 {
    let longest = seq.settings.width.max(seq.settings.height);
    if max_side == 0 || longest <= max_side {
        return 1.0;
    }
    // both sides are far below 2^24, so the casts are exact
    let exact = max_side as f32 / longest as f32;
    let (w, h) = filmcraft_engine::render::output_size(seq, exact);
    if u32::try_from(w.max(h)).is_ok_and(|side| side <= max_side) {
        return exact;
    }
    // The renderer rounds each side: aim half a pixel lower, so that rounding cannot take the
    // longest side past `max_side`.
    (max_side as f32 - 0.5) / longest as f32
}

/// What the alpha bytes of straight RGBA say: [`Alpha::Opaque`] when every pixel is covered, else
/// [`Alpha::Straight`].
fn alpha_of(rgba: &[u8]) -> Alpha {
    if rgba.as_chunks::<4>().0.iter().all(|[_, _, _, a]| *a == 255) { Alpha::Opaque } else { Alpha::Straight }
}

/// The answer, once the picture is what was asked for: `size.0 * size.1 * 4` bytes and no side
/// longer than `max_side`. The renderer answers an empty picture when it cannot allocate one.
fn frame_data(stamp: Stamp, size: (usize, usize), alpha: Alpha, rgba: Vec<u8>, max_side: u32) -> Result<FrameData, LinkError> {
    let (w, h) = size;
    let bytes = w.checked_mul(h).and_then(|pixels| pixels.checked_mul(4));
    if w == 0 || h == 0 || bytes != Some(rgba.len()) {
        return Err(LinkError::Remote(format!(
            "FilmCraft: could not render the frame: the renderer returned {} bytes for a {w}x{h} picture (not enough memory?)",
            rgba.len()
        )));
    }
    let (Ok(width), Ok(height)) = (u32::try_from(w), u32::try_from(h)) else {
        return Err(LinkError::Remote(format!("FilmCraft: could not render the frame: a {w}x{h} picture is too large for a link")));
    };
    if max_side != 0 && width.max(height) > max_side {
        return Err(LinkError::Remote(format!(
            "FilmCraft: could not render the frame: the picture came out {width}x{height}, larger than the {max_side} pixels asked for"
        )));
    }
    Ok(FrameData { stamp, width, height, alpha, rgba })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use filmcraft_engine::project::{ItemKind, Label, MediaClip, MediaRef, SequenceSettings, TrackKind};
    use filmcraft_engine::render::SourceMap;
    use filmcraft_engine::time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};
    use filmcraft_media::generators::GeneratorSource;
    use filmcraft_media::{Generator, MediaSource};

    use super::*;

    const W: u32 = 64;
    const H: u32 = 36;
    const STAMP: Stamp = Stamp { size: 7, mtime_ns: 9 };

    /// A 64x36 sequence at 24 fps: nothing in its first second, then one second of a red matte
    /// that fills the frame.
    fn a_gap_then_red() -> (Project, ItemId, SourceMap) {
        let rate = FrameRate::FPS_24;
        let mut p = Project::new("f");
        let g = GeneratorSource::new(Generator::ColorMatte { color: [1.0, 0.0, 0.0, 1.0] }, W, H, rate, Tick(10 * TICKS_PER_SECOND));
        let info = g.info().clone();
        let id = p.add_item(
            "red",
            Label::Iris,
            ItemKind::Media(Box::new(MediaClip {
                media: MediaRef::Generator(g.generator.clone()),
                info,
                interpret: Default::default(),
                mark_in: None,
                mark_out: None,
                markers: vec![],
                offline: false,
                proxy: None,
                proxy_made_from: None,
                identity: None,
                last_read: None,
            })),
            None,
        );
        let mut map = SourceMap::default();
        map.0.insert(id, filmcraft_engine::render::arc_source(g));
        let seq = p.new_sequence("s", SequenceSettings { width: W, height: H, frame_rate: rate, ..Default::default() }, 1, 1, None);
        let mut ti = p.make_track_item(id, TrackKind::Video, rate.tick_of(24), TimeRange::new(Tick::ZERO, rate.tick_of(24)), rate).unwrap();
        ti.scale_to_frame = true;
        p.sequence_mut(seq).unwrap().video_tracks[0].items.push(ti);
        (p, seq, map)
    }

    fn ask(p: &Project, seq: ItemId, map: &SourceMap, frame: i64, max_side: u32, transparent: bool) -> FrameData {
        render_frame(p, seq, map, STAMP, Ask { frame, max_side, transparent }).unwrap()
    }

    fn pixel_at(f: &FrameData, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * f.width as usize + x as usize) * 4;
        [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
    }

    #[test]
    fn a_frame_nothing_covers_is_transparent_when_asked_and_black_when_not() {
        let (p, seq, map) = a_gap_then_red();
        let clear = ask(&p, seq, &map, 0, 0, true);
        assert_eq!((clear.width, clear.height, clear.stamp), (W, H, STAMP));
        assert_eq!(clear.rgba.len(), (W * H * 4) as usize);
        assert_eq!(clear.alpha, Alpha::Straight);
        assert!(clear.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 0), "nothing is drawn in the gap");
        let black = ask(&p, seq, &map, 0, 0, false);
        assert_eq!((black.width, black.height, black.alpha), (W, H, Alpha::Opaque));
        assert!(black.rgba.as_chunks::<4>().0.iter().all(|px| *px == [0, 0, 0, 255]), "the gap over black");
    }

    #[test]
    fn the_clip_shows_and_the_alpha_named_is_what_the_bytes_hold() {
        let (p, seq, map) = a_gap_then_red();
        for transparent in [true, false] {
            let red = ask(&p, seq, &map, 30, 0, transparent);
            assert_eq!(red.rgba.len(), (W * H * 4) as usize);
            let [r, g, b, a] = pixel_at(&red, W / 2, H / 2);
            assert!(r > 200 && g < 50 && b < 50 && a == 255, "red in the middle: {:?}", [r, g, b, a]);
            let all_opaque = red.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255);
            assert_eq!(red.alpha == Alpha::Opaque, all_opaque);
            assert_ne!(red.alpha, Alpha::Premultiplied);
        }
        assert_eq!(alpha_of(&[9, 9, 9, 255, 1, 2, 3, 255]), Alpha::Opaque);
        assert_eq!(alpha_of(&[9, 9, 9, 255, 1, 2, 3, 254]), Alpha::Straight);
    }

    #[test]
    fn the_longest_side_is_at_most_max_side() {
        let (p, seq, map) = a_gap_then_red();
        for transparent in [true, false] {
            let half = ask(&p, seq, &map, 30, W / 2, transparent);
            assert_eq!((half.width, half.height), (W / 2, H / 2));
            assert_eq!(half.rgba.len(), (half.width * half.height * 4) as usize);
            let [r, g, _, _] = pixel_at(&half, half.width / 2, half.height / 2);
            assert!(r > 200 && g < 50, "the same picture, smaller");
        }
        for max_side in [2, 7, 33, 63] {
            let small = ask(&p, seq, &map, 30, max_side, true);
            assert!(small.width.max(small.height) <= max_side, "{}x{} for {max_side}", small.width, small.height);
            assert!(small.width >= 1 && small.height >= 1);
            assert_eq!(small.rgba.len(), (small.width * small.height * 4) as usize);
        }
    }

    /// One picture of 4:2:0 video, with an edge between strong colours at every third chroma sample.
    struct StillVideo(filmcraft_media::MediaInfo);

    impl MediaSource for StillVideo {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.0
        }
        fn video_frame(&self, _: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            use filmcraft_frame::{Chroma, PixelData, VideoFrame};
            let (cw, ch) = (W as usize / 2, H as usize / 2);
            let edges = |a: u8, b: u8| Arc::new((0..cw * ch).map(|i| if ((i % cw) / 3) % 2 == 0 { a } else { b }).collect::<Vec<u8>>());
            let luma = Arc::new(vec![120; (W * H) as usize]);
            Ok(Arc::new(VideoFrame {
                data: PixelData::Yuv8 { planes: [luma, edges(100, 150), edges(98, 158)], chroma: Chroma::C420, alpha: None },
                ..VideoFrame::transparent_f32(W, H)
            }))
        }
        fn audio(&self, _: i64, frames: usize, rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            Ok(filmcraft_frame::AudioBuffer::silence(rate, 2, frames))
        }
    }

    #[test]
    fn a_keyed_video_clip_looks_as_the_monitors_planned_frame_does() {
        use filmcraft_engine::project::{ParamValue, find_effect};
        use filmcraft_engine::render::plan::{DeviceCaps, FramePlan, execute_cpu, plan_frame};
        let (mut p, seq, mut map) = a_gap_then_red();
        let id = p.sequence(seq).unwrap().video_tracks[0].items[0].item;
        let info = map.0.get(&id).unwrap().info().clone();
        map.0.insert(id, Arc::new(StillVideo(info)));
        let mut key = find_effect("color_key").unwrap().instance();
        for (name, value) in [("color", ParamValue::Color([0.5, 0.4, 0.3, 1.0])), ("tolerance", ParamValue::Float(30.0)), ("feather", ParamValue::Float(50.0))]
        {
            key.param_mut(name).unwrap().value = value;
        }
        // the plain ramp, which makes part of this picture see-through; Remove Fringe would leave it whole
        key.params.remove("fringe");
        p.sequence_mut(seq).unwrap().video_tracks[0].items[0].effects.push(key);
        let opts = RenderOptions { captions: CAPTIONS, ..Default::default() };
        let plan = plan_frame(&p, seq, FrameRate::FPS_24.tick_of(30), opts, DeviceCaps::ALL, &map);
        assert!(matches!(plan, FramePlan::Layers { .. }), "planned as one image");
        let shown = execute_cpu(&plan);
        assert!(shown.to_rgba8().chunks(4).any(|p| p[3] < 255), "the key removes something");
        for transparent in [true, false] {
            let want = if transparent { shown.to_rgba8() } else { shown.over_black_rgba8() };
            let got = ask(&p, seq, &map, 30, 0, transparent);
            let d = want.iter().zip(&got.rgba).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(d <= 1, "transparent {transparent}: {d} steps from the monitor's picture");
        }
    }

    #[test]
    fn a_picture_is_never_enlarged() {
        let (p, seq, map) = a_gap_then_red();
        for max_side in [0, W, 4 * W] {
            let full = ask(&p, seq, &map, 30, max_side, false);
            assert_eq!((full.width, full.height), (W, H), "max_side {max_side}");
        }
    }

    #[test]
    fn frames_outside_the_sequence_are_its_first_and_its_last() {
        let (p, seq, map) = a_gap_then_red();
        let count = crate::targets::frame_count(p.sequence(seq).unwrap());
        assert!(count > 30, "the sequence ends with the clip");
        let first = ask(&p, seq, &map, 0, 0, true);
        let last = ask(&p, seq, &map, count - 1, 0, true);
        assert_ne!(first, last, "the gap and the clip");
        for before in [-1, -5_000, i64::MIN] {
            assert_eq!(ask(&p, seq, &map, before, 0, true), first);
        }
        for after in [count, count + 5_000, i64::MAX] {
            assert_eq!(ask(&p, seq, &map, after, 0, true), last);
        }
        assert_eq!(frame_in_range(12, 0), 0, "a sequence with nothing on its tracks has frame 0 only");
    }

    #[test]
    fn what_is_not_a_sequence_and_a_frame_size_past_the_limits_are_errors() {
        let (mut p, seq, map) = a_gap_then_red();
        assert!(render_frame(&p, ItemId(seq.0 + 1_000), &map, STAMP, Ask { frame: 0, max_side: 0, transparent: false }).is_err());
        // a size only a damaged project file can hold: refused before a picture is allocated
        p.sequence_mut(seq).unwrap().settings.width = 100_000;
        p.sequence_mut(seq).unwrap().settings.height = 100_000;
        for max_side in [0, 16] {
            assert!(render_frame(&p, seq, &map, STAMP, Ask { frame: 0, max_side, transparent: true }).is_err());
        }
    }

    #[test]
    fn a_sequence_wider_than_a_link_carries_is_served_smaller_only() {
        let (mut p, seq, map) = a_gap_then_red();
        // inside FilmCraft's limits (a panorama), past what a link carries
        p.sequence_mut(seq).unwrap().settings.width = 20_000;
        assert!(render_frame(&p, seq, &map, STAMP, Ask { frame: 0, max_side: 0, transparent: true }).is_err(), "full size");
        let small = ask(&p, seq, &map, 0, 64, true);
        assert!(small.width <= 64 && small.width > small.height && small.height >= 1, "{}x{}", small.width, small.height);
        assert_eq!(small.rgba.len(), (small.width * small.height * 4) as usize);
    }

    /// A linked composition that no longer answers.
    struct Gone(filmcraft_media::MediaInfo);

    impl MediaSource for Gone {
        fn info(&self) -> &filmcraft_media::MediaInfo {
            &self.0
        }
        fn video_frame(&self, _: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
            Err(filmcraft_media::MediaError::Offline("the application is gone".into()))
        }
        fn audio(&self, _: i64, _: usize, _: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
            Err(filmcraft_media::MediaError::Offline("the application is gone".into()))
        }
    }

    /// `p` with item `id` a linked composition that no longer answers, and the pool's provider.
    fn gone(mut p: Project, id: ItemId) -> (Arc<Project>, filmcraft_engine::media_pool::PoolProvider) {
        let media = p.item_mut(id).unwrap().as_media_mut().unwrap();
        media.media = MediaRef::File { path: "/nowhere/intro.craftlink".into() };
        let pool = Arc::new(filmcraft_engine::media_pool::MediaPool::default());
        pool.insert(id, Arc::new(Gone(media.info.clone())));
        let p = Arc::new(p);
        let sources = pool.full_res_provider(p.clone(), Arc::new(filmcraft_engine::FsServices));
        (p, sources)
    }

    #[test]
    fn a_frame_without_its_linked_composition_is_an_error() {
        let (p, seq, _) = a_gap_then_red();
        let id = p.sequence(seq).unwrap().video_tracks[0].items[0].item;
        let (p, sources) = gone(p, id);
        let e = render_watched(&p, seq, sources, STAMP, Ask { frame: 24, max_side: 0, transparent: false }).unwrap_err();
        assert!(e.to_string().contains("linked composition red"), "{e}");
    }
}
