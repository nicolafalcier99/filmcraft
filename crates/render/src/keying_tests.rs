//! The keyers over the clip they key: the same picture on two tracks, a key on the top one,
//! compared with the one clip alone.

use super::*;
use filmcraft_color::{linear_to_srgb, srgb_to_linear};
use filmcraft_frame::{AudioBuffer, VideoFrame};
use filmcraft_media::{FrameRequest, MediaInfo, MediaSource};
use filmcraft_project::{Label, MediaClip, MediaRef, SequenceSettings, TrackKind, find_effect};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, TimeRange};

const W: usize = 320;
const H: usize = 180;
const SCREEN: [f32; 3] = [0.1, 0.75, 0.2];

/// A still picture given as linear RGBA.
struct Picture {
    info: MediaInfo,
    px: Vec<f32>,
}

impl MediaSource for Picture {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn video_frame(&self, _req: FrameRequest) -> filmcraft_media::Result<Arc<VideoFrame>> {
        Ok(Arc::new(VideoFrame::rgba_f32(W as u32, H as u32, self.px.clone())))
    }
    fn audio(&self, _start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        Ok(AudioBuffer::silence(sample_rate, 2, frames))
    }
}

/// `picture` (display-encoded colour per pixel, opaque) rendered alone, or with a second copy above it
/// that carries `effect`.
fn render(picture: &dyn Fn(usize, usize) -> [f32; 3], effect: Option<(&str, &[(&str, ParamValue)])>) -> Image {
    let px = (0..W * H)
        .flat_map(|i| {
            let c = picture(i % W, i / W).map(srgb_to_linear);
            [c[0], c[1], c[2], 1.0]
        })
        .collect();
    let shape = filmcraft_media::generators::GeneratorSource::new(
        filmcraft_media::Generator::BlackVideo,
        W as u32,
        H as u32,
        FrameRate::FPS_24,
        Tick(10 * TICKS_PER_SECOND),
    );
    let info = shape.info().clone();
    let mut p = Project::new("k");
    let item = p.add_item(
        "picture",
        Label::Iris,
        ItemKind::Media(Box::new(MediaClip {
            media: MediaRef::Generator(shape.generator.clone()),
            info: info.clone(),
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
    map.0.insert(item, Arc::new(Picture { info, px }) as SharedSource);
    let rate = FrameRate::FPS_24;
    let seq = p.new_sequence("s", SequenceSettings { width: W as u32, height: H as u32, frame_rate: rate, ..Default::default() }, 2, 0, None);
    for track in 0..if effect.is_some() { 2 } else { 1 } {
        let mut ti = p.make_track_item(item, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, rate.tick_of(48)), rate).unwrap();
        if let (1, Some((id, params))) = (track, effect) {
            let mut e = find_effect(id).unwrap().instance();
            for (name, value) in params {
                e.params.get_mut(*name).unwrap().value = value.clone();
            }
            ti.effects.push(e);
        }
        p.sequence_mut(seq).unwrap().video_tracks[track].items.push(ti);
    }
    render_sequence(&p, seq, Tick::ZERO, RenderOptions::default(), &map)
}

/// The largest difference of two pictures at a pixel, in 8-bit steps of the display (values above
/// white counted too).
fn steps(a: &Image, b: &Image, x: usize, y: usize) -> f32 {
    let (p, q) = (a.get(x, y), b.get(x, y));
    (0..3).map(|k| (linear_to_srgb(p[k].max(0.0)) - linear_to_srgb(q[k].max(0.0))).abs() * 255.0).fold((p[3] - q[3]).abs() * 255.0, f32::max)
}

fn worst(a: &Image, b: &Image, area: impl Fn(usize, usize) -> bool) -> f32 {
    (0..W * H).filter(|i| area(i % W, i / W)).map(|i| steps(a, b, i % W, i / W)).fold(0.0, f32::max)
}

fn colour(c: [f32; 3]) -> ParamValue {
    ParamValue::Color([c[0], c[1], c[2], 1.0])
}

fn fl(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

/// Colours that share the green key's hue without being the screen, and some that do not.
fn no_screen(x: usize, y: usize) -> [f32; 3] {
    let swatches = [
        [0.62, 0.68, 0.60],
        [0.35, 0.50, 0.28],
        [0.55, 0.62, 0.45],
        [0.80, 0.62, 0.50],
        [0.45, 0.65, 0.85],
        [0.50, 0.50, 0.50],
        [0.80, 0.20, 0.18],
        [0.90, 0.92, 0.80],
    ];
    let shade = 0.7 + 0.3 * y as f32 / H as f32;
    swatches[x * swatches.len() / W].map(|v| v * shade)
}

#[test]
fn ultra_key_leaves_colours_it_does_not_remove() {
    let one = render(&no_screen, None);
    for setting in [0u32, 1, 2] {
        let pair = render(&no_screen, Some(("ultra_key", &[("key_color", colour(SCREEN)), ("setting", ParamValue::Choice(setting))])));
        let d = worst(&one, &pair, |_, _| true);
        assert!(d <= 1.0, "setting {setting}: nothing is screen, yet the picture changed by {d} steps");
    }
}

/// A screen on the left, a soft edge into a pale subject, and a subject that reflects the screen.
fn green_screen(x: usize, _y: usize) -> [f32; 3] {
    let subject = [0.78, 0.70, 0.62];
    let tinted = [0.55, 0.68, 0.50];
    if x >= 220 {
        return tinted;
    }
    let cover = ((x as f32 - 90.0) / 30.0).clamp(0.0, 1.0);
    [0, 1, 2].map(|k| SCREEN[k] + (subject[k] - SCREEN[k]) * cover)
}

#[test]
fn ultra_key_suppresses_spill_at_the_soft_edge_only() {
    let one = render(&green_screen, None);
    let key = |spill: f64| {
        let params = [("key_color", colour(SCREEN)), ("setting", ParamValue::Choice(3)), ("spill", fl(spill)), ("desaturate", fl(25.0))];
        render(&green_screen, Some(("ultra_key", &params)))
    };
    let (kept, suppressed) = (key(0.0), key(50.0));
    // the screen is removed and shows the clip below, the subject is untouched: opaque, spill and all
    assert!(worst(&one, &suppressed, |x, _| x < 90) <= 1.0, "screen");
    assert!(worst(&one, &suppressed, |x, _| x >= 160) <= 1.0, "opaque subject changed by {}", worst(&one, &suppressed, |x, _| x >= 160));
    // without spill suppression the pair is the one clip everywhere
    assert!(worst(&one, &kept, |_, _| true) <= 1.0, "spill 0: {}", worst(&one, &kept, |_, _| true));
    // with it, every clearly green pixel of the fringe loses a good part of its green, the barely
    // keyed ones beside the subject too (read in Color Channel, which shows the colour alone)
    let colour_of = |spill: f64| {
        let params = [("key_color", colour(SCREEN)), ("setting", ParamValue::Choice(3)), ("spill", fl(spill)), ("output", ParamValue::Choice(2))];
        render(&green_screen, Some(("ultra_key", &params)))
    };
    let (kept, suppressed) = (colour_of(0.0), colour_of(50.0));
    let green = |img: &Image, x: usize| {
        let p = img.get(x, 90);
        (linear_to_srgb(p[1]) - (linear_to_srgb(p[0]) + linear_to_srgb(p[2])) / 2.0) * 255.0
    };
    for x in (90..120).filter(|&x| green(&kept, x) > 24.0) {
        assert!(green(&suppressed, x) < 0.65 * green(&kept, x), "x {x}: {} of {} steps of green left", green(&suppressed, x), green(&kept, x));
    }
}

/// Highlights above white, as HDR footage has them, in soft ramps of brightness and hue.
fn bright(x: usize, y: usize) -> [f32; 3] {
    let v = 2.0 * x as f32 / W as f32;
    let t = y as f32 / H as f32;
    [v, v * (1.0 - 0.6 * t), v * t]
}

#[test]
fn colour_and_luma_keys_leave_values_above_white() {
    let one = render(&bright, None);
    for (effect, params) in [
        ("color_key", vec![("color", colour([0.5, 0.3, 0.2])), ("tolerance", fl(40.0)), ("feather", fl(30.0))]),
        ("luma_key", vec![("threshold", fl(80.0)), ("cutoff", fl(20.0))]),
    ] {
        let pair = render(&bright, Some((effect, &params)));
        let d = worst(&one, &pair, |_, _| true);
        assert!(d <= 1.0, "{effect}: {d} steps");
    }
}
