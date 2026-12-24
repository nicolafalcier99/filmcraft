//! The keyers over the clip they key: the same picture on two tracks, a key on the top one,
//! compared with the one clip alone; and what the keys may and may not do to the colour of what they keep.

use super::*;
use filmcraft_color::{linear_to_srgb, srgb_to_linear};
use filmcraft_frame::{AudioBuffer, VideoFrame};
use filmcraft_media::{FrameRequest, MediaInfo, MediaSource};
use filmcraft_project::{Label, MediaClip, MediaRef, SequenceSettings, TrackKind, find_effect};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, TimeRange};

const W: usize = 320;
const H: usize = 180;
const SCREEN: [f32; 3] = [0.1, 0.75, 0.2];

/// A still picture.
struct Picture {
    info: MediaInfo,
    frame: Arc<VideoFrame>,
}

impl MediaSource for Picture {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn video_frame(&self, _req: FrameRequest) -> filmcraft_media::Result<Arc<VideoFrame>> {
        Ok(self.frame.clone())
    }
    fn audio(&self, _start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        Ok(AudioBuffer::silence(sample_rate, 2, frames))
    }
}

/// `picture` (display-encoded colour per pixel, opaque) rendered alone, or with a second copy above it
/// that carries `effect`.
fn render(picture: &dyn Fn(usize, usize) -> [f32; 3], effect: Option<(&str, &[(&str, ParamValue)])>) -> Image {
    render_with_alpha(&|x, y| (picture(x, y), 1.0), effect)
}

/// [`render`] of a picture with a coverage of its own (the colour is straight).
fn render_with_alpha(picture: &dyn Fn(usize, usize) -> ([f32; 3], f32), effect: Option<(&str, &[(&str, ParamValue)])>) -> Image {
    render_tracks(picture, effect, 0..if effect.is_some() { 2 } else { 1 })
}

/// The copy that carries `effect` alone, over nothing.
fn render_top(picture: &dyn Fn(usize, usize) -> ([f32; 3], f32), effect: (&str, &[(&str, ParamValue)])) -> Image {
    render_tracks(picture, Some(effect), 1..2)
}

fn render_tracks(picture: &dyn Fn(usize, usize) -> ([f32; 3], f32), effect: Option<(&str, &[(&str, ParamValue)])>, tracks: std::ops::Range<usize>) -> Image {
    let s = stack(float_frame(picture), tracks, None, &|track, item| {
        if let (1, Some((id, params))) = (track, effect) {
            item.effects.push(with_params(id, params));
        }
    });
    render_sequence(&s.p, s.seq, Tick::ZERO, RenderOptions::default(), &s.map)
}

/// A key here is one without Remove Fringe, as a project saved before the switch holds it: with it a
/// key takes the removed colour out of the soft edge, so a copy no longer covers the clip below with
/// the clip's own pixels there. `edge_key_tests` covers the switch.
fn with_params(id: &str, params: &[(&str, ParamValue)]) -> filmcraft_project::EffectInstance {
    let mut e = find_effect(id).unwrap().instance();
    if id == "color_key" || id == "luma_key" {
        e.params.remove("fringe");
    }
    for (name, value) in params {
        e.params.get_mut(*name).unwrap_or_else(|| panic!("{id}: no param {name}")).value = value.clone();
    }
    e
}

struct Stack {
    p: Project,
    seq: ItemId,
    map: SourceMap,
}

/// Two seconds of a still `frame` on each of `tracks` at 24 fps, every copy changed by `edit`, read in
/// the colour space `space` when there is one.
fn stack(frame: VideoFrame, tracks: std::ops::Range<usize>, space: Option<filmcraft_color::ColorSpace>, edit: &dyn Fn(usize, &mut TrackItem)) -> Stack {
    let rate = FrameRate::FPS_24;
    let shape =
        filmcraft_media::generators::GeneratorSource::new(filmcraft_media::Generator::BlackVideo, W as u32, H as u32, rate, Tick(10 * TICKS_PER_SECOND));
    let info = shape.info().clone();
    let mut p = Project::new("k");
    let item = p.add_item(
        "picture",
        Label::Iris,
        ItemKind::Media(Box::new(MediaClip {
            media: MediaRef::Generator(shape.generator.clone()),
            info: info.clone(),
            interpret: filmcraft_project::Interpretation { color_space: space, ..Default::default() },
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
    map.0.insert(item, Arc::new(Picture { info, frame: Arc::new(frame) }) as SharedSource);
    let seq = p.new_sequence("s", SequenceSettings { width: W as u32, height: H as u32, frame_rate: rate, ..Default::default() }, 2, 0, None);
    for track in tracks {
        let mut ti = p.make_track_item(item, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, rate.tick_of(48)), rate).unwrap();
        edit(track, &mut ti);
        p.sequence_mut(seq).unwrap().video_tracks[track].items.push(ti);
    }
    Stack { p, seq, map }
}

impl Stack {
    /// Frame 13 as the CPU compositor draws it.
    fn shown(&self) -> Image {
        render_sequence(&self.p, self.seq, FrameRate::FPS_24.tick_of(13), RenderOptions::default(), &self.map)
    }

    fn tracks(&mut self) -> &mut Vec<filmcraft_project::Track> {
        &mut self.p.sequence_mut(self.seq).unwrap().video_tracks
    }

    /// The plan for the GPU compositor at `frame`, run by the CPU's executor. Every layer of it must
    /// have been drawn by the CPU: the executor does not stand in for the shader's reading of video.
    fn planned(&self, frame: i64) -> Image {
        let t = FrameRate::FPS_24.tick_of(frame);
        let plan = plan::plan_frame(&self.p, self.seq, t, RenderOptions::default(), plan::DeviceCaps::ALL, &self.map);
        let plan::FramePlan::Layers { layers, .. } = &plan else { panic!("planned as one image") };
        assert!(layers.iter().all(|l| matches!(l.frame.data, PixelData::RgbaF32(_))), "a layer is left to the shader");
        plan::execute_cpu(&plan)
    }
}

/// A 4:2:0 video picture with an edge between strong colours at every third chroma sample.
fn video() -> VideoFrame {
    let (cw, ch) = (W / 2, H / 2);
    let luma = (0..W * H).map(|i| (90 + (i % W) * 60 / W) as u8).collect();
    let edges = |a: u8, b: u8, at: usize| (0..cw * ch).map(|i| if ((i % cw) / 3 + (i / cw) / 3 + at).is_multiple_of(2) { a } else { b }).collect();
    VideoFrame {
        data: PixelData::Yuv8 {
            planes: [Arc::new(luma), Arc::new(edges(110, 140, 0)), Arc::new(edges(108, 148, 1))],
            chroma: filmcraft_frame::Chroma::C420,
            alpha: None,
        },
        color: filmcraft_color::ColorInfo::REC709,
        ..VideoFrame::transparent_f32(W as u32, H as u32)
    }
}

/// The three keys at settings that take [`video`] away in part, and leave no other mark on it.
fn plain_keys() -> [filmcraft_project::EffectInstance; 3] {
    let teal = || ("key_color", colour([0.3, 0.45, 0.4]));
    [
        with_params("color_key", &[("color", colour([0.3, 0.45, 0.4])), ("tolerance", fl(20.0)), ("feather", fl(50.0))]),
        with_params("luma_key", &[("threshold", fl(60.0)), ("cutoff", fl(20.0))]),
        with_params("ultra_key", &[teal(), ("setting", ParamValue::Choice(3)), ("spill", fl(0.0))]),
    ]
}

/// A key on a colour [`video`] does not have: it removes nothing, and its copy covers the one below.
fn idle_key() -> filmcraft_project::EffectInstance {
    with_params("color_key", &[("color", colour([1.0, 1.0, 1.0])), ("tolerance", fl(0.0)), ("feather", fl(0.0))])
}

#[test]
fn a_key_on_layers_drawn_on_the_cpu_gives_the_one_clip() {
    use filmcraft_project::{Keyframe, Mask, MaskPath, Param, TimeInterpolation};
    let plain: &dyn Fn(&mut TrackItem) = &|_| {};
    let half_speed: &dyn Fn(&mut TrackItem) = &|item| {
        item.speed = 0.5;
        item.time_interpolation = TimeInterpolation::FrameBlending;
    };
    let shutter: &dyn Fn(&mut TrackItem) = &|item| {
        let motion = item.effect_mut("motion").unwrap();
        motion.params.insert("motion_blur".into(), Param::new(ParamValue::Bool(true)));
        let mut position = Param::new(ParamValue::Vec2(filmcraft_geom::Vec2::new(60.0, 90.0)));
        position.keyframes =
            [(0, 60.0), (48, 260.0)].map(|(f, x)| Keyframe::new(FrameRate::FPS_24.tick_of(f), ParamValue::Vec2(filmcraft_geom::Vec2::new(x, 90.0)))).to_vec();
        motion.params.insert("position".into(), position);
    };
    let mask: &dyn Fn(&mut TrackItem) = &|item| {
        let window = MaskPath::rect(40.0, 20.0, 240.0, 140.0);
        item.effect_mut("opacity").unwrap().masks.push(Mask::new("m", window));
    };
    let emboss: &dyn Fn(&mut TrackItem) = &|item| item.effects.push(with_params("emboss", &[]));
    for (what, space, change) in [
        ("log footage", Some(filmcraft_color::ColorSpace::SLog3SGamut3Cine), plain),
        ("Frame Blending at half speed", None, half_speed),
        ("Motion's shutter", None, shutter),
        ("an opacity mask", None, mask),
        ("an effect only the CPU draws", None, emboss),
    ] {
        let one = stack(video(), 0..1, space, &|_, item| change(item)).planned(13);
        // the shutter mixes a moving matte and a moving picture each for itself, so what a key thins
        // under it is not the one clip's blur, however alike the copies are read
        let keys = if what == "Motion's shutter" { Vec::new() } else { plain_keys().to_vec() };
        for key in keys.into_iter().chain([idle_key()]) {
            let pair = stack(video(), 0..2, space, &|track, item| {
                change(item);
                if track == 1 {
                    item.effects.push(key.clone());
                }
            });
            // where the clip covers the frame in part, two copies cover more of it than one
            let d = worst(&one, &pair.planned(13), |x, y| one.get(x, y)[3] > 0.999);
            assert!(d <= 1.0, "{what}, {}: {d} steps from the one clip", key.effect);
        }
    }
}

#[test]
fn a_held_or_echoed_picture_of_a_keyed_clip_is_the_picture_of_its_own_frame() {
    // the source is one still picture: whichever frame an effect shows, it must look the same
    let [key, ..] = plain_keys();
    let now = stack(video(), 0..1, None, &|_, item| item.effects.push(key.clone())).planned(24);
    let held = with_params("posterize_time", &[("rate", fl(12.0))]);
    let echoed = with_params("echo", &[("time", fl(-0.125)), ("count", fl(2.0)), ("decay", fl(1.0)), ("operator", ParamValue::Choice(1))]);
    for (what, effect) in [("Posterize Time", held), ("Echo", echoed)] {
        let s = stack(video(), 0..1, None, &|_, item| item.effects.extend([effect.clone(), key.clone()]));
        for frame in [24, 25] {
            let d = worst(&now, &s.planned(frame), |_, _| true);
            assert!(d <= 0.01, "{what}, frame {frame}: {d} steps from the clip without it");
        }
    }
}

/// `s` with an unseen clip on V1, which a Linear Wipe brings in from frame 12 to 24.
fn with_unseen_wipe(mut s: Stack, media: ItemId) -> Stack {
    let rate = FrameRate::FPS_24;
    let mut clip = s.p.make_track_item(media, TrackKind::Video, rate.tick_of(12), TimeRange::new(Tick::ZERO, rate.tick_of(24)), rate).unwrap();
    clip.effect_mut("opacity").unwrap().params.get_mut("opacity").unwrap().value = fl(0.0);
    let to = Some(clip.id);
    let track = &mut s.p.sequence_mut(s.seq).unwrap().video_tracks[0];
    assert!(track.items.is_empty());
    track.items.push(clip);
    track.transitions.push(filmcraft_project::Transition {
        id: Default::default(),
        effect: find_effect("linear_wipe").unwrap().instance(),
        start: rate.tick_of(12),
        duration: rate.tick_of(12),
        from: None,
        to,
        align: Default::default(),
        reverse: false,
    });
    s
}

/// A sequence that shows the one of `inner` on V2, with `effects` on that clip.
fn nest(inner: Stack, effects: &[filmcraft_project::EffectInstance]) -> Stack {
    let Stack { mut p, seq, map } = inner;
    let settings = p.sequence(seq).unwrap().settings.clone();
    let outer = p.new_sequence("outer", settings, 2, 0, None);
    let rate = FrameRate::FPS_24;
    let mut item = p.make_track_item(seq, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, rate.tick_of(48)), rate).unwrap();
    item.effects.extend(effects.iter().cloned());
    p.sequence_mut(outer).unwrap().video_tracks[1].items.push(item);
    Stack { p, seq: outer, map }
}

/// `s` with an adjustment layer of `width` pixels on V2, centred on `x`, that carries `effects`.
fn adjusted(mut s: Stack, width: usize, x: f64, effects: &[filmcraft_project::EffectInstance]) -> Stack {
    let rate = FrameRate::FPS_24;
    let kind = ItemKind::AdjustmentLayer { width: width as u32, height: H as u32, rate, duration: rate.tick_of(48) };
    let layer = s.p.add_item("Adjustment Layer", Label::Lavender, kind, None);
    let mut item = s.p.make_track_item(layer, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, rate.tick_of(48)), rate).unwrap();
    let at = ParamValue::Vec2(filmcraft_geom::Vec2::new(x, H as f64 / 2.0));
    item.effect_mut("motion").unwrap().params.insert("position".into(), filmcraft_project::Param::new(at));
    item.effects.extend(effects.iter().cloned());
    s.p.sequence_mut(s.seq).unwrap().video_tracks[1].items.push(item);
    s
}

/// [`adjusted`] over the whole frame.
fn under_adjustment(s: Stack, effects: &[filmcraft_project::EffectInstance]) -> Stack {
    adjusted(s, W, W as f64 / 2.0, effects)
}

#[test]
fn a_wipe_on_another_track_does_not_change_a_clip_the_cpu_draws() {
    // while the wipe shows, the CPU renders the whole frame
    let [key, ..] = plain_keys();
    let keyed = || stack(video(), 1..2, None, &|_, item| item.effects.push(key.clone()));
    let plain = || stack(video(), 1..2, None, &|_, _| {});
    for (what, s) in [
        ("a keyed clip", keyed()),
        ("a keyed clip in a nested sequence", nest(keyed(), &[])),
        ("a key on a nested sequence", nest(plain(), std::slice::from_ref(&key))),
    ] {
        let media = *s.map.0.keys().next().unwrap();
        let s = with_unseen_wipe(s, media);
        let shot = |frame: i64| {
            let plan = plan::plan_frame(&s.p, s.seq, FrameRate::FPS_24.tick_of(frame), RenderOptions::default(), plan::DeviceCaps::ALL, &s.map);
            assert_eq!(matches!(plan, plan::FramePlan::Image(_)), (12..24).contains(&frame), "{what}, frame {frame}");
            plan::execute_cpu(&plan)
        };
        let before = shot(11);
        for frame in [12, 18, 23] {
            let d = worst(&before, &shot(frame), |_, _| true);
            assert!(d <= 0.01, "{what}: {d} steps between the frame before the wipe and frame {frame}");
        }
    }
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

/// A screen on the left, a soft edge of 12 pixels that moves by one pixel from the first row to the
/// last, a pale subject, and far from the screen a surface that reflects it.
fn green_screen(x: usize, y: usize) -> [f32; 3] {
    let tinted = [0.55, 0.68, 0.50];
    if x >= 220 {
        return tinted;
    }
    screen_to_subject((x as f32 + y as f32 / H as f32 - 90.0) / 12.0)
}

/// The screen covered by a pale subject to the share `cover`, mixed as the display shows it.
fn screen_to_subject(cover: f32) -> [f32; 3] {
    let cover = cover.clamp(0.0, 1.0);
    [0, 1, 2].map(|k| SCREEN[k] + (SUBJECT[k] - SCREEN[k]) * cover)
}

const SUBJECT: [f32; 3] = [0.78, 0.70, 0.62];

/// How much greener than its red and blue a pixel is, in 8-bit steps of the display.
fn green(p: [f32; 4]) -> f32 {
    (linear_to_srgb(p[1]) - (linear_to_srgb(p[0]) + linear_to_srgb(p[2])) / 2.0) * 255.0
}

/// What spill suppression at 50, with the presets' Range 50 and Desaturate 25, leaves of [`green`] in a
/// colour (display values) where it works in full.
fn green_after_full_suppression(c: [f32; 3]) -> f32 {
    let others = (c[0] + c[2]) / 2.0;
    let excess = (c[1] - (c[0].max(c[2]) + others) / 2.0).max(0.0);
    (c[1] - 0.5 * excess - others) * (1.0 - 0.25 * (excess * 4.0).min(1.0)) * 255.0
}

/// The matte of a picture drawn with the Alpha Channel output.
fn matte_at(img: &Image, x: usize, y: usize) -> f32 {
    linear_to_srgb(img.get(x, y)[0])
}

#[test]
fn ultra_key_suppresses_spill_at_the_soft_edge_only() {
    let one = render(&green_screen, None);
    let key = |spill: f64, output: u32| {
        let params = [
            ("key_color", colour(SCREEN)),
            ("setting", ParamValue::Choice(3)),
            ("spill", fl(spill)),
            ("desaturate", fl(25.0)),
            ("output", ParamValue::Choice(output)),
        ];
        render(&green_screen, Some(("ultra_key", &params)))
    };
    let (kept, suppressed) = (key(0.0, 0), key(50.0, 0));
    // the screen is removed and shows the clip below; the subject, and the surface far from the
    // screen that the key only thins, are as they were
    assert!(worst(&one, &suppressed, |x, _| x < 88) <= 1.0, "screen");
    assert!(worst(&one, &suppressed, |x, _| x >= 104) <= 1.0, "subject changed by {}", worst(&one, &suppressed, |x, _| x >= 104));
    // without spill suppression the pair is the one clip everywhere
    assert!(worst(&one, &kept, |_, _| true) <= 1.0, "spill 0: {}", worst(&one, &kept, |_, _| true));
    // with it, the whole fringe is suppressed in full, up to where the key takes 2 % of a pixel
    // (read in Color Channel, which shows the colour alone)
    let (matte, suppressed) = (key(50.0, 1), key(50.0, 2));
    let mut barely = 0;
    for (x, y) in (88..104).flat_map(|x| (0..H).map(move |y| (x, y))) {
        let a = matte_at(&matte, x, y);
        if !(0.3..0.975).contains(&a) {
            continue;
        }
        barely += usize::from(a > 0.85);
        let (is, want) = (green(suppressed.get(x, y)), green_after_full_suppression(green_screen(x, y)));
        assert!((is - want).abs() < 0.5, "{x}, {y}, matte {a}: {is} steps of green, {want} with full suppression");
    }
    assert!(barely > 50, "only {barely} pixels with a matte between 0.85 and 0.975");
}

/// What a key leaves of [`green`] at the soft edge of [`green_screen`], against what its spill suppression
/// leaves where it works in full, over the pixels of which `raw`, the matte before Contrast, leaves a share
/// between 0.6 and 0.975: the largest difference, and how many of those pixels `matte` holds opaque.
fn fringe_left(raw: &Image, matte: &Image, shown: &Image, full: impl Fn([f32; 3]) -> f32) -> (f32, usize) {
    let (mut most, mut opaque) = (0.0f32, 0);
    for (x, y) in (88..104).flat_map(|x| (0..H).map(move |y| (x, y))) {
        if !(0.6..0.975).contains(&matte_at(raw, x, y)) || matte_at(matte, x, y) <= 0.0 {
            continue;
        }
        opaque += usize::from(matte_at(matte, x, y) > 0.9999);
        most = most.max((green(shown.get(x, y)) - full(green_screen(x, y))).abs());
    }
    (most, opaque)
}

#[test]
fn ultra_key_suppresses_spill_where_contrast_makes_a_thinned_pixel_opaque_again() {
    let one = render(&green_screen, None);
    let key = |contrast: f64, output: u32| {
        let params = [
            ("key_color", colour(SCREEN)),
            ("setting", ParamValue::Choice(3)),
            ("spill", fl(50.0)),
            ("desaturate", fl(25.0)),
            ("contrast", fl(contrast)),
            ("output", ParamValue::Choice(output)),
        ];
        render(&green_screen, Some(("ultra_key", &params)))
    };
    let raw = key(0.0, 1);
    for contrast in [10.0, 50.0, 100.0] {
        let (most, opaque) = fringe_left(&raw, &key(contrast, 1), &key(contrast, 2), green_after_full_suppression);
        assert!(opaque > 50, "Contrast {contrast}: only {opaque} thinned pixels are opaque again");
        assert!(most < 0.5, "Contrast {contrast}: {most} steps of green from full suppression");
        // what the matte left opaque before Contrast is not an edge
        let d = worst(&one, &key(contrast, 0), |x, _| x >= 104);
        assert!(d <= 1.0, "Contrast {contrast}: the subject changed by {d} steps");
    }
}

#[test]
fn the_aggressive_setting_suppresses_the_spill_its_contrast_makes_opaque() {
    let rows = filmcraft_project::effect::ultra_key_setting(2).unwrap();
    let run = |contrast: Option<f64>, output: u32| {
        let mut params: Vec<(&str, ParamValue)> = rows.iter().map(|(id, v)| (*id, fl(*v))).collect();
        params.extend([("key_color", colour(SCREEN)), ("output", ParamValue::Choice(output))]);
        // Aggressive as it is, or its values with another Contrast
        params.push(("setting", ParamValue::Choice(if contrast.is_some() { 3 } else { 2 })));
        if let Some(contrast) = contrast {
            params.push(("contrast", fl(contrast)));
        }
        render(&green_screen, Some(("ultra_key", &params)))
    };
    // its own Desaturate, 50, takes half of what is left where the excess is large
    let full = |c: [f32; 3]| {
        let others = (c[0] + c[2]) / 2.0;
        let excess = (c[1] - (c[0].max(c[2]) + others) / 2.0).max(0.0);
        (c[1] - 0.5 * excess - others) * (1.0 - 0.5 * (excess * 4.0).min(1.0)) * 255.0
    };
    let (most, opaque) = fringe_left(&run(Some(0.0), 1), &run(None, 1), &run(None, 2), full);
    assert!(opaque > 20, "only {opaque} thinned pixels are opaque again");
    assert!(most < 0.5, "{most} steps of green from full suppression");
}

/// A slider with keyframes plays them under every ready Setting. One without keyframes stays at the Setting's value,
/// whatever is stored.
#[test]
fn an_animated_ultra_key_slider_works_under_every_setting() {
    let run = |setting: u32, sliders: &[(&str, ParamValue)], id: &str, param: filmcraft_project::Param| {
        let mut e = with_params("ultra_key", sliders);
        e.params.insert("key_color".into(), filmcraft_project::Param::new(colour(SCREEN)));
        e.params.insert("setting".into(), filmcraft_project::Param::new(ParamValue::Choice(setting)));
        e.params.insert(id.into(), param);
        let s = stack(float_frame(&|x, y| (green_screen(x, y), 1.0)), 1..2, None, &|_, item| item.effects.push(e.clone()));
        render_sequence(&s.p, s.seq, Tick::ZERO, RenderOptions::default(), &s.map)
    };
    const CUSTOM: u32 = 3;
    for setting in 0..CUSTOM {
        let rows = filmcraft_project::effect::ultra_key_setting(setting).unwrap();
        let ready: Vec<(&str, ParamValue)> = rows.iter().map(|(id, v)| (*id, fl(*v))).collect();
        let stale: Vec<(&str, ParamValue)> = rows.iter().map(|(id, _)| (*id, fl(1.0))).collect();
        for id in ["tolerance", "choke"] {
            let still = |v: f64| filmcraft_project::Param::new(fl(v));
            let keyed = filmcraft_project::Param::animated(fl(1.0), vec![filmcraft_project::Keyframe::new(Tick::ZERO, fl(100.0))]);
            let row = rows.iter().find(|(k, _)| *k == id).unwrap().1;
            let unkeyed = run(setting, &stale, id, still(100.0));
            assert_eq!(worst(&unkeyed, &run(CUSTOM, &ready, id, still(row)), |_, _| true), 0.0, "{id} without keyframes, Setting {setting}");
            let own = run(setting, &stale, id, keyed);
            assert!(worst(&unkeyed, &own, |_, _| true) > 1.0, "{id}: its keyframes do nothing under Setting {setting}");
            assert_eq!(worst(&own, &run(CUSTOM, &ready, id, still(100.0)), |_, _| true), 0.0, "{id}: the others keep Setting {setting}");
        }
    }
}

/// A pure green screen with a cyan subject right beside it, opaque to the key although green is one of
/// its two strong channels.
fn cyan_beside_green(x: usize, _y: usize) -> [f32; 3] {
    if x < 160 { [0.0, 0.75, 0.0] } else { [0.0, 0.75, 0.75] }
}

#[test]
fn ultra_key_leaves_an_opaque_colour_beside_the_screen() {
    let one = render(&cyan_beside_green, None);
    // the Default setting, and Custom with Contrast
    for (setting, contrast) in [(0, 0.0), (3, 50.0), (3, 100.0)] {
        let key = |output: u32| {
            let params = [
                ("key_color", colour([0.0, 0.75, 0.0])),
                ("setting", ParamValue::Choice(setting)),
                ("contrast", fl(contrast)),
                ("output", ParamValue::Choice(output)),
            ];
            render(&cyan_beside_green, Some(("ultra_key", &params)))
        };
        let matte = key(1);
        assert!((0..W).all(|x| (matte_at(&matte, x, 90) - if x < 160 { 0.0 } else { 1.0 }).abs() < 1e-3), "the screen goes, the subject is opaque");
        for (output, what) in [(0, "Composite"), (2, "Color Channel")] {
            let d = worst(&one, &key(output), |x, _| x >= 160);
            assert!(d <= 0.01, "{what}, Contrast {contrast}: an opaque pixel changed by {d} steps");
        }
    }
}

/// A disc of one colour, which the key thins but does not remove, on nothing.
fn disc(x: usize, y: usize) -> ([f32; 3], f32) {
    let inside = (x as f32 - 160.0).hypot(y as f32 - 90.0) < 60.0;
    ([0.35, 0.50, 0.28], if inside { 1.0 } else { 0.0 })
}

#[test]
fn ultra_key_does_not_take_a_clips_own_transparency_for_removed_screen() {
    let key = |output: u32| {
        let params = [("key_color", colour(SCREEN)), ("setting", ParamValue::Choice(0)), ("output", ParamValue::Choice(output))];
        // over an empty track: the keyed copy alone
        render_top(&disc, ("ultra_key", &params))
    };
    let (matte, shown) = (key(1), key(2));
    let a = matte_at(&matte, 160, 90);
    assert!((0.3..0.9).contains(&a), "the disc is thinned, not removed and not opaque: {a}");
    let one = render_with_alpha(&disc, None);
    let d = worst(&one, &shown, |_, _| true);
    assert!(d <= 1.0, "nothing was removed, yet the disc changed by {d} steps");
}

/// Color Key that takes the whole screen of [`green_screen`] away and leaves most of its soft edge.
fn screen_gone() -> filmcraft_project::EffectInstance {
    with_params("color_key", &[("color", colour(SCREEN)), ("tolerance", fl(80.0)), ("feather", fl(0.0))])
}

/// Ultra Key at its default setting, showing the colours it leaves.
fn ultra_colours() -> filmcraft_project::EffectInstance {
    with_params("ultra_key", &[("key_color", colour(SCREEN)), ("output", ParamValue::Choice(2))])
}

/// `picture` as a frame of float pixels.
fn float_frame(picture: &dyn Fn(usize, usize) -> ([f32; 3], f32)) -> VideoFrame {
    let px = (0..W * H).flat_map(|i| {
        let (c, a) = picture(i % W, i / W);
        let c = c.map(|v| srgb_to_linear(v) * a);
        [c[0], c[1], c[2], a]
    });
    VideoFrame::rgba_f32(W as u32, H as u32, px.collect())
}

/// `picture` on V1 with `effects`.
fn clip_with(picture: &dyn Fn(usize, usize) -> ([f32; 3], f32), effects: &[filmcraft_project::EffectInstance]) -> Stack {
    stack(float_frame(picture), 0..1, None, &|_, item| item.effects.extend(effects.iter().cloned()))
}

/// `s` with its clip on V1 cut by `matte`, a copy of it with an effect on V2, which is hidden.
fn cut_by_a_track(mut s: Stack, matte: filmcraft_project::EffectInstance) -> Stack {
    let tracks = s.tracks();
    let mut copy = tracks[0].items[0].clone();
    copy.effects.retain(|e| e.def().is_some_and(|d| d.intrinsic));
    copy.effects.push(matte);
    tracks[1].items.push(copy);
    tracks[1].enabled = false;
    s
}

/// Track Matte Key by the alpha of V2.
fn matte_of_v2() -> filmcraft_project::EffectInstance {
    with_params("track_matte", &[("matte", ParamValue::Choice(2))])
}

#[test]
fn ultra_key_suppresses_spill_beside_screen_an_earlier_key_removed() {
    let screen = |effects: &[filmcraft_project::EffectInstance]| clip_with(&|x, y| (green_screen(x, y), 1.0), effects);
    let alone = screen(&[ultra_colours()]).shown();
    let held = with_params("posterize_time", &[("rate", fl(12.0))]);
    let between = with_params("invert", &[("blend", fl(100.0))]);
    let keyed = || screen(&[screen_gone()]);
    let cutout = with_params(
        "logo_cutout",
        &[("background", ParamValue::Choice(2)), ("color", colour(SCREEN)), ("threshold", fl(40.0)), ("unmultiply", ParamValue::Bool(false))],
    );
    for (what, s) in [
        ("on the clip", screen(&[screen_gone(), ultra_colours()])),
        ("after a Logo Cutout", screen(&[cutout, ultra_colours()])),
        ("with an effect between them", screen(&[screen_gone(), between, ultra_colours()])),
        ("in a held picture", screen(&[screen_gone(), ultra_colours(), held.clone()])),
        ("on an adjustment layer", under_adjustment(screen(&[]), &[screen_gone(), ultra_colours()])),
        ("a Track Matte Key", cut_by_a_track(screen(&[matte_of_v2(), ultra_colours()]), screen_gone())),
        ("in a nested sequence", nest(keyed(), &[ultra_colours()])),
        ("in a nested sequence, held", nest(keyed(), &[ultra_colours(), held])),
        ("two sequences deep", nest(nest(keyed(), &[]), &[ultra_colours()])),
        ("on an adjustment layer in a nested sequence", nest(under_adjustment(screen(&[]), &[screen_gone()]), &[ultra_colours()])),
        ("a Track Matte Key in a nested sequence", nest(cut_by_a_track(screen(&[matte_of_v2()]), screen_gone()), &[ultra_colours()])),
        ("on the clip under the adjustment layer", under_adjustment(keyed(), &[ultra_colours()])),
    ] {
        let pair = s.shown();
        assert!((0..80).all(|x| pair.get(x, 90)[3] == 0.0), "{what}: the screen is still there");
        let straight = |img: &Image, x: usize, y: usize| Image::unpremul(img.get(x, y));
        let mut fringe = 0;
        for (x, y) in (84..104).flat_map(|x| (0..H).map(move |y| (x, y))) {
            if pair.get(x, y)[3] < 0.5 {
                continue;
            }
            let of = |c: [f32; 3]| green([c[0], c[1], c[2], 1.0]);
            let (was, want, is) = (of(green_screen(x, y).map(srgb_to_linear)), of(straight(&alone, x, y)), of(straight(&pair, x, y)));
            fringe += usize::from(was - want > 5.0);
            assert!((is - want).abs() < 0.5, "{what}: {x}, {y}: {is} steps of green of {was}, {want} with Ultra Key alone");
        }
        assert!(fringe > 50, "{what}: only {fringe} pixels of the edge have a fringe to lose");
    }
}

#[test]
fn only_a_key_that_works_on_what_ultra_key_gets_makes_transparency_removed_screen() {
    let one = render_with_alpha(&disc, None);
    let off = filmcraft_project::EffectInstance { enabled: false, ..screen_gone() };
    let ultra = || [ultra_colours()];
    // removes all of the disc
    let gone = || with_params("color_key", &[("color", colour([0.35, 0.50, 0.28])), ("tolerance", fl(50.0)), ("feather", fl(0.0))]);
    // the disc up to frame 24, and from there a copy with a key
    let keyed_later = || {
        let mut s = clip_with(&disc, &[]);
        let half = FrameRate::FPS_24.tick_of(24);
        let items = &mut s.tracks()[0].items;
        let mut next = items[0].clone();
        items[0].duration = half;
        (next.start, next.duration) = (half, half);
        next.effects.push(idle_key());
        items.push(next);
        s
    };
    // a copy with a key on V2 that `change` keeps out of the picture
    let unseen = |change: &dyn Fn(&mut filmcraft_project::Track)| {
        let mut s = clip_with(&disc, &[]);
        let tracks = s.tracks();
        let mut copy = tracks[0].items[0].clone();
        copy.effects.push(idle_key());
        tracks[1].items.push(copy);
        change(&mut tracks[1]);
        s
    };
    let keyed_above = || {
        let mut s = under_adjustment(clip_with(&disc, &[]), &ultra());
        let tracks = s.tracks();
        let mut above = tracks[0].clone();
        above.items[0].effects.push(gone());
        tracks.push(above);
        s
    };
    let no_matte = with_params("track_matte", &[]);
    let missing_matte = with_params("track_matte", &[("matte", ParamValue::Choice(9))]);
    for (what, s) in [
        ("off", clip_with(&disc, &[off.clone(), ultra_colours()])),
        ("later", clip_with(&disc, &[ultra_colours(), idle_key()])),
        ("a Track Matte Key without a matte", clip_with(&disc, &[no_matte, ultra_colours()])),
        ("a Track Matte Key by a track that is not there", clip_with(&disc, &[missing_matte, ultra_colours()])),
        ("a nested sequence without a key", nest(clip_with(&disc, &[]), &ultra())),
        ("off in a nested sequence", nest(clip_with(&disc, std::slice::from_ref(&off)), &ultra())),
        ("at another time of a nested sequence", nest(keyed_later(), &ultra())),
        ("on a hidden track of a nested sequence", nest(unseen(&|track| track.enabled = false), &ultra())),
        ("on a clip of a nested sequence that is off", nest(unseen(&|track| track.items[0].enabled = false), &ultra())),
        ("no key under an adjustment layer", under_adjustment(clip_with(&disc, &[]), &ultra())),
        ("off under an adjustment layer", under_adjustment(clip_with(&disc, &[off]), &ultra())),
        ("at another time under an adjustment layer", under_adjustment(keyed_later(), &ultra())),
        ("above the adjustment layer", keyed_above()),
    ] {
        let d = worst(&one, &s.shown(), |_, _| true);
        assert!(d <= 1.0, "{what}: nothing was removed before Ultra Key, yet the disc changed by {d} steps");
    }
}

#[test]
fn ultra_key_does_not_take_a_border_its_cleanup_thins_for_removed_screen() {
    // Choke and Soften thin the matte along the picture's border, or that of the clip's own transparency, and
    // Contrast makes nothing of what is left there
    let settings = [(0.0, 20.0), (0.0, 50.0), (50.0, 0.0), (50.0, 50.0)];
    for (choke, soften) in settings {
        let key = |output: u32| {
            vec![
                ("key_color", colour(SCREEN)),
                ("setting", ParamValue::Choice(3)),
                ("choke", fl(choke)),
                ("soften", fl(soften)),
                ("contrast", fl(25.0)),
                ("output", ParamValue::Choice(output)),
            ]
        };
        let what = format!("Choke {choke}, Soften {soften}");
        for flat in [[0.35, 0.50, 0.28], [0.25, 0.45, 0.20]] {
            let picture = |_: usize, _: usize| flat;
            let matte = render(&picture, Some(("ultra_key", &key(1))));
            assert!(matte_at(&matte, 160, 90) > 0.125, "{what}: {flat:?} is not to be removed: {}", matte_at(&matte, 160, 90));
            let (one, pair) = (render(&picture, None), render(&picture, Some(("ultra_key", &key(0)))));
            let d = worst(&one, &pair, |_, _| true);
            assert!(d <= 1.0, "{what}: nothing of {flat:?} is screen, yet the picture changed by {d} steps");
        }
        if choke == 0.0 {
            // a speck of screen that Soften fills in stays in the picture, so it is not removed either
            let speck = |x: usize, y: usize| if (160..162).contains(&x) && (90..92).contains(&y) { SCREEN } else { [0.35, 0.50, 0.28] };
            let d = worst(&render(&speck, None), &render(&speck, Some(("ultra_key", &key(0)))), |_, _| true);
            assert!(d <= 1.0, "{what}: the speck is not removed, yet the picture changed by {d} steps");
        }
        let d = worst(&render_with_alpha(&disc, None), &render_top(&disc, ("ultra_key", &key(2))), |_, _| true);
        assert!(d <= 1.0, "{what}: nothing was removed, yet the disc changed by {d} steps");
        // beside a real screen the fringe still goes
        let edge = |spill: f64| {
            let params: Vec<_> = key(2).into_iter().chain([("spill", fl(spill)), ("desaturate", fl(25.0))]).collect();
            render(&green_screen, Some(("ultra_key", &params)))
        };
        let (kept, suppressed) = (edge(0.0), edge(50.0));
        let mut fringe = 0;
        for (x, y) in (88..104).flat_map(|x| (0..H).map(move |y| (x, y))) {
            let was = green(kept.get(x, y));
            // nearly opaque: the suppression fades out there
            if kept.get(x, y)[3] < 0.999 || screen_to_subject((x as f32 + y as f32 / H as f32 - 90.0) / 12.0)[0] > 0.7 {
                continue;
            }
            let full = green_after_full_suppression(green_screen(x, y));
            if was - full > 5.0 {
                fringe += 1;
                let is = green(suppressed.get(x, y));
                assert!((is - full).abs() < 0.5, "{what}: {x}, {y}: {is} steps of green of {was}, {full} with full suppression");
            }
        }
        assert!(fringe > 50, "{what}: only {fringe} pixels of the edge have a fringe to lose");
    }
}

/// The screen on the left half, and on the right a surface that the key only thins.
fn screen_beside_a_thinned_surface(x: usize, _y: usize) -> ([f32; 3], f32) {
    (if x < W / 2 { SCREEN } else { [0.35, 0.50, 0.28] }, 1.0)
}

#[test]
fn ultra_key_does_not_take_screen_that_stays_in_the_picture_for_removed() {
    use filmcraft_project::{Mask, MaskPath};
    let one = clip_with(&screen_beside_a_thinned_surface, &[]).shown();
    let half = (W / 2) as f64;
    // a hard mask: under a feather some of the screen beside it does go in part
    let window = |left: f64, right: f64| {
        let mut mask = Mask::new("m", MaskPath::rect(left, 0.0, right, H as f64));
        mask.feather.value = fl(0.0);
        mask
    };
    let masked = |left: f64, right: f64| {
        let mut key = ultra_colours();
        key.masks.push(window(left, right));
        key
    };
    let (right_half, whole) = (masked(half, W as f64), masked(0.0, W as f64));
    let clip = |effects: &[filmcraft_project::EffectInstance]| clip_with(&screen_beside_a_thinned_surface, effects);
    let left_gone = with_params("color_key", &[("color", colour(SCREEN)), ("tolerance", fl(5.0)), ("feather", fl(0.0))]);
    let opacity_mask = || {
        let mut s = under_adjustment(clip(&[]), &[ultra_colours()]);
        s.tracks()[1].items[0].effect_mut("opacity").unwrap().masks.push(window(half, W as f64));
        s
    };
    for (what, s) in [
        ("a mask on the effect", clip(std::slice::from_ref(&right_half))),
        ("a mask on the effect of an adjustment layer", under_adjustment(clip(&[]), std::slice::from_ref(&right_half))),
        ("an adjustment layer over the right half", adjusted(clip(&[]), W / 2, half * 1.5, &[ultra_colours()])),
        ("that layer with a mask on its effect", adjusted(clip(&[]), W / 2, half * 1.5, &[whole])),
        ("that layer with another key before", adjusted(clip(&[]), W / 2, half * 1.5, &[left_gone, ultra_colours()])),
        ("an adjustment layer with an opacity mask", opacity_mask()),
    ] {
        let d = worst(&one, &s.shown(), |_, _| true);
        assert!(d <= 1.0, "{what}: no screen was removed, yet the picture changed by {d} steps");
    }
    // a mask around the screen and its soft edge changes nothing in them
    let edge = |key| clip_with(&|x, y| (green_screen(x, y), 1.0), &[key]).shown();
    let d = worst(&edge(ultra_colours()), &edge(masked(0.0, 200.0)), |x, _| x < 190);
    assert!(d <= 0.01, "a mask around the edge changed it by {d} steps");
}

#[test]
fn ultra_key_spill_suppression_lifts_no_colour_above_white() {
    for subject in [[1.0, 1.0, 0.0], [0.0, 1.0, 1.0]] {
        let beside = |x: usize, _: usize| (if x < 160 { [0.0, 1.0, 0.0] } else { subject }, 1.0);
        let key = |spill: f64| {
            let params = [
                ("key_color", colour([0.0, 1.0, 0.0])),
                ("setting", ParamValue::Choice(3)),
                ("spill", fl(spill)),
                ("range", fl(100.0)),
                ("desaturate", fl(0.0)),
                ("spill_luma", fl(100.0)),
                ("soften", fl(20.0)),
                ("output", ParamValue::Choice(2)),
            ];
            render_top(&beside, ("ultra_key", &params))
        };
        let (kept, suppressed) = (key(0.0), key(100.0));
        assert!(worst(&kept, &suppressed, |x, _| x >= 160) > 20.0, "{subject:?} has spill to suppress");
        let most = suppressed.px.iter().fold(0.0f32, |a, v| a.max(*v));
        assert!(most <= 1.0001, "{subject:?}: {most} of white");
    }
}

/// Ultra Key at its default setting on a picture of `w`×`h` pixels that shows a `scale` of its clip's:
/// the source colours, the matte, and the colour each pixel keeps.
fn keyed_alone(w: usize, h: usize, scale: f32, picture: &(dyn Fn(usize, usize) -> [f32; 3] + Sync)) -> (Image, Image, Image) {
    keyed_alone_with(w, h, scale, &[], picture)
}

/// [`keyed_alone`] with `params` changed.
fn keyed_alone_with(
    w: usize,
    h: usize,
    scale: f32,
    params: &[(&str, ParamValue)],
    picture: &(dyn Fn(usize, usize) -> [f32; 3] + Sync),
) -> (Image, Image, Image) {
    let mut one = Image::new(w, h);
    for (i, p) in one.px.chunks_mut(4).enumerate() {
        let c = picture(i % w, i / w).map(srgb_to_linear);
        p.copy_from_slice(&[c[0], c[1], c[2], 1.0]);
    }
    let run = |output: u32| {
        let mut e = with_params("ultra_key", params);
        e.params.get_mut("key_color").unwrap().value = colour(SCREEN);
        e.params.get_mut("output").unwrap().value = ParamValue::Choice(output);
        let mut img = one.clone();
        let cx = effects::FxCtx {
            t: Tick::ZERO,
            px_scale: scale,
            mask_scale: scale,
            seconds: 0.0,
            timecode: "",
            clip_name: "",
            project: None,
            env: None,
            frame_rate: 24.0,
            speed: 1.0,
            working: filmcraft_color::WorkingSpace::Rec709,
            after_key: false,
            reach: Default::default(),
        };
        effects::apply(&mut img, &e, &cx);
        img
    };
    let (matte, kept) = (run(1), run(2));
    (one, matte, kept)
}

#[test]
fn ultra_key_suppresses_spill_in_wide_soft_edges() {
    // edges as wide as motion blur and defocus make them, given for a clip 1920 pixels wide: in
    // linear light, as a lens or a shutter mixes them; the same shot at every size
    for edge in [30.0f32, 100.0, 200.0] {
        for (w, scale) in [(1920usize, 1.0f32), (960, 0.5), (3840, 1.0)] {
            let size = w as f32 / 1920.0;
            let mixed = |x: usize, _: usize| {
                let cover = ((x as f32 / size - 600.0) / edge).clamp(0.0, 1.0);
                [0, 1, 2].map(|k| {
                    let (s, f) = (srgb_to_linear(SCREEN[k]), srgb_to_linear(SUBJECT[k]));
                    linear_to_srgb(s + (f - s) * cover)
                })
            };
            let (one, matte, kept) = keyed_alone(w, 16, scale, &mixed);
            for cover in [0.4f32, 0.5, 0.6] {
                let x = ((600.0 + edge * cover) * size) as usize;
                let (was, is) = (one.get(x, 8), kept.get(x, 8));
                let a = matte_at(&matte, x, 8);
                assert!((0.3..0.95).contains(&a), "matte {a}");
                let full = green_after_full_suppression([0, 1, 2].map(|k| linear_to_srgb(was[k])));
                let share = (green(was) - green(is)) / (green(was) - full);
                assert!(share > 0.7, "{w} wide, a {edge} px edge, {cover} covered, matte {a}: {share} of the suppression");
            }
        }
    }
}

#[test]
fn ultra_key_suppresses_spill_around_small_holes_in_full() {
    // screen seen through a gap of a few pixels, its rim half covered by the subject
    for hole in [4usize, 8, 16] {
        // at every place on the grid the search for removed parts works on
        for shift in 0..4 {
            let at = 200 + shift;
            let gap = |x: usize, y: usize| {
                let inside = |v: usize, rim: usize| v + rim >= at && v < at + hole + rim;
                match (inside(x, 0) && inside(y, 0), inside(x, 2) && inside(y, 2)) {
                    (true, _) => SCREEN,
                    (_, true) => screen_to_subject(0.6),
                    _ => SUBJECT,
                }
            };
            let (one, matte, kept) = keyed_alone(1920, 420, 1.0, &gap);
            let (x, y) = (at - 1, at + hole / 2);
            let a = matte_at(&matte, x, y);
            assert!((0.3..0.95).contains(&a), "matte {a}");
            let was = one.get(x, y);
            let (is, full) = (green(kept.get(x, y)), green_after_full_suppression([0, 1, 2].map(|k| linear_to_srgb(was[k]))));
            assert!((is - full).abs() < 0.5, "a hole of {hole} px at {at}: {is} steps of green of {}, {full} with full suppression", green(was));
        }
    }
}

#[test]
fn ultra_key_suppresses_spill_beside_dim_screen_that_choke_removes() {
    // unevenly lit screen that the matte alone leaves in part: the level of Choke takes the rest away
    let subject = [0.75, 0.55, 0.45];
    for (screen, choke) in [([0.12, 0.42, 0.18], 50.0), ([0.10, 0.38, 0.15], 50.0), ([0.08, 0.33, 0.12], 100.0)] {
        let edge = |x: usize, _: usize| {
            let cover = ((x as f32 + 0.5 - 600.0) / 30.0).clamp(0.0, 1.0);
            [0, 1, 2].map(|k| screen[k] + (subject[k] - screen[k]) * cover)
        };
        let run = |choke: f64| {
            let params = [("setting", ParamValue::Choice(3)), ("spill", fl(50.0)), ("desaturate", fl(25.0)), ("choke", fl(choke))];
            keyed_alone_with(1920, 16, 1.0, &params, &edge)
        };
        let raw = matte_at(&run(0.0).1, 300, 8);
        let (_, matte, kept) = run(choke);
        assert!(raw > 0.125 && matte_at(&matte, 300, 8) < 0.125, "{screen:?}: Choke {choke} removes the screen, not the matte alone: {raw}");
        let mut fringe = 0;
        for x in 600..630 {
            if !(0.1..0.95).contains(&matte_at(&matte, x, 8)) {
                continue;
            }
            let c = edge(x, 8);
            let (was, is, full) = (green([c[0], c[1], c[2], 1.0].map(srgb_to_linear)), green(kept.get(x, 8)), green_after_full_suppression(c));
            fringe += usize::from(was - full > 5.0);
            assert!((is - full).abs() < 0.5, "{screen:?}, Choke {choke}, {x}: {is} steps of green of {was}, {full} with full suppression");
        }
        assert!(fringe > 5, "{screen:?}, Choke {choke}: only {fringe} pixels of the edge have a fringe to lose");
    }
}

#[test]
fn ultra_key_leaves_a_thinned_surface_around_a_removed_speck() {
    let surface = [0.35, 0.50, 0.28];
    // at every place on the grid the search for removed parts works on
    for shift in 0..4 {
        let at = 960 + shift;
        let speck = |x: usize, y: usize| if (at..at + 2).contains(&x) && (200..202).contains(&y) { SCREEN } else { surface };
        let (one, matte, kept) = keyed_alone(1920, 400, 1.0, &speck);
        assert!(matte_at(&matte, at, 200) < 0.01 && (0.3..0.95).contains(&matte_at(&matte, 300, 200)), "the speck goes, the surface is thinned");
        let far = |i: &usize| (i % 1920).abs_diff(at) >= 40 || (i / 1920).abs_diff(200) >= 40;
        let d = (0..1920 * 400).filter(far).map(|i| steps(&one, &kept, i % 1920, i / 1920)).fold(0.0, f32::max);
        assert!(d <= 1.0, "a speck at {at} changed the surface 40 px and more away by {d} steps");
    }
}

/// Smooth noise from 0 to 1 whose features are `size` pixels wide.
fn noise(x: usize, y: usize, size: usize, seed: u32) -> f32 {
    let corner = |x: usize, y: usize| {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        ((h ^ (h >> 15)) >> 8) as f32 / (1u32 << 24) as f32
    };
    let (gx, gy) = (x / size, y / size);
    let (tx, ty) = ((x % size) as f32 / size as f32, (y % size) as f32 / size as f32);
    let top = corner(gx, gy) + (corner(gx + 1, gy) - corner(gx, gy)) * tx;
    let bottom = corner(gx, gy + 1) + (corner(gx + 1, gy + 1) - corner(gx, gy + 1)) * tx;
    top + (bottom - top) * ty
}

/// Leaves in light and shade, from yellow to blue greens.
fn foliage(x: usize, y: usize) -> [f32; 3] {
    let light = 0.45 * noise(x, y, 40, 1) + 0.30 * noise(x, y, 12, 2) + 0.25 * noise(x, y, 4, 3);
    let hue = 0.5 * noise(x, y, 30, 4) + 0.5 * noise(x, y, 8, 5);
    let g = 0.15 + 0.6 * light;
    [g * (0.17 + 0.6 * hue), g, g * (0.2 + 0.3 * noise(x, y, 10, 6))]
}

#[test]
fn ultra_key_leaves_the_colour_strength_of_a_natural_picture() {
    let (w, h) = (960, 540);
    let (one, matte, kept) = keyed_alone(w, h, 1.0, &foliage);
    let gone = (0..w * h).filter(|i| matte_at(&matte, i % w, i / w) < 0.125).count() as f32 / (w * h) as f32;
    assert!((0.02..0.08).contains(&gone), "a few percent of the leaves are removed: {gone}");
    // the keyed copy over the clip itself, and the mean of its strongest less its weakest channel
    let strength = |colour: &dyn Fn(usize, usize) -> [f32; 3]| {
        let of = |i: usize| {
            let c = colour(i % w, i / w).map(|v| linear_to_srgb(v.max(0.0)));
            f64::from(c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])) * 255.0
        };
        (0..w * h).map(of).sum::<f64>() / (w * h) as f64
    };
    let below = strength(&|x, y| foliage(x, y).map(srgb_to_linear));
    let pair = strength(&|x, y| {
        let (a, over, under) = (matte_at(&matte, x, y), kept.get(x, y), one.get(x, y));
        [0, 1, 2].map(|k| over[k] * a + under[k] * (1.0 - a))
    });
    // the soft edges of what is removed do lose some
    assert!((below - pair).abs() < below * 0.03, "colour strength {below} of the one clip, {pair} of the pair");
}

#[test]
fn ultra_key_reaches_as_far_from_a_grainy_screen_as_from_a_clean_one() {
    // a screen in the corner of a small picture, with single pixels that stay, and a wide soft edge
    let screen = |grain: bool| {
        keyed_alone(640, 120, 1.0, &move |x: usize, y: usize| {
            if grain && x < 126 && noise(x, y, 1, 9) < 0.05 { SUBJECT } else { screen_to_subject((x as f32 - 133.0) / 46.0) }
        })
    };
    let ((_, _, clean), (_, matte, grainy)) = (screen(false), screen(true));
    let stay = (0..126 * 120).filter(|i| matte_at(&matte, i % 126, i / 126) > 0.9).count();
    assert!(stay > 400, "only {stay} pixels of grain stay");
    for (x, y) in (133..179).flat_map(|x| (0..120).map(move |y| (x, y))) {
        let d = steps(&clean, &grainy, x, y);
        assert!(d <= 1.0, "{x}, {y}: {d} steps between the edges of a clean and a grainy screen");
    }
}

/// How green the middle row of a keyed picture 1920 pixels wide stays from 0 to 39 pixels right of `from`.
/// It shows a hole in `subject` from `at` on, `core` pixels wide, as high (from row 80 + `down`) when it is
/// `square`, or else through the whole height. Its `rim` pixels wide edges are mixed in linear light.
fn green_beside_hole(at: usize, down: usize, core: usize, rim: f32, square: bool, subject: [f32; 3], from: usize) -> Vec<f32> {
    let hole = |x: usize, y: usize| {
        let outside = |v: usize, start: usize| (start as f32 - v as f32).max(v as f32 - (start + core - 1) as f32).max(0.0);
        let d = outside(x, at).max(if square { outside(y, 80 + down) } else { 0.0 });
        let cover = (d / rim).min(1.0);
        [0, 1, 2].map(|k| {
            let (s, f) = (srgb_to_linear(SCREEN[k]), srgb_to_linear(subject[k]));
            linear_to_srgb(s + (f - s) * cover)
        })
    };
    let (_, _, kept) = keyed_alone(1920, 200, 1.0, &hole);
    (0..40).map(|d| green(kept.get(from + d, 80 + down + core / 2))).collect()
}

/// The largest difference of two rows of greens, and where it is.
fn largest_change(a: &[f32], b: &[f32]) -> (f32, usize) {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).zip(0..).fold((0.0, 0), |m, v| if v.0 > m.0 { v } else { m })
}

/// Holes with an edge as soft as motion makes it in a pale subject, and hard ones in a surface the key thins.
const HOLES: [(f32, [f32; 3]); 2] = [(30.0, SUBJECT), (1.0, [0.35, 0.50, 0.28])];

#[test]
fn ultra_key_spill_suppression_moves_with_a_small_hole() {
    // a pan by one pixel at a time, over every place on the grid the search for removed parts works on
    for (rim, subject) in HOLES {
        for (core, square) in [4usize, 16, 32].into_iter().flat_map(|c| [(c, false), (c, true)]) {
            for (dx, dy) in [(1usize, 0usize), (0, 1), (1, 1)] {
                let rows: Vec<_> = (0..8).map(|t| green_beside_hole(960 + t * dx, t * dy, core, rim, square, subject, 960 + t * dx + core)).collect();
                for (t, pair) in rows.windows(2).enumerate() {
                    let (d, at) = largest_change(&pair[0], &pair[1]);
                    // beside a hard hole of 4 pixels all of the suppression ends within 4 pixels
                    let most = if core == 4 && rim < 4.0 { 9.0 } else { 3.0 };
                    let hole = format!("a hole of {core} px, square {square}, with an edge of {rim} px, from {t} to {} px by {dx},{dy}", t + 1);
                    assert!(d <= most, "{hole}: {d} steps of green at {at} px");
                }
            }
        }
    }
}

#[test]
fn ultra_key_spill_suppression_grows_evenly_with_a_hole() {
    for (rim, subject) in HOLES {
        for square in [false, true] {
            let rows: Vec<_> = (4..48).map(|core| green_beside_hole(960, 0, core, rim, square, subject, 960 + core)).collect();
            for (t, pair) in rows.windows(2).enumerate() {
                let (d, at) = largest_change(&pair[0], &pair[1]);
                assert!(d <= 10.0, "a hole of {} px and one more, square {square}, with an edge of {rim} px: {d} steps of green at {at} px", t + 4);
            }
        }
    }
}

/// Highlights above white, as HDR footage has them, in soft ramps of brightness and hue.
fn bright(x: usize, y: usize) -> [f32; 3] {
    let v = 2.0 * x as f32 / W as f32;
    let t = y as f32 / H as f32;
    [v, v * (1.0 - 0.6 * t), v * t]
}

#[test]
fn keys_leave_values_above_white() {
    let one = render(&bright, None);
    for (effect, params) in [
        ("color_key", vec![("color", colour([0.5, 0.3, 0.2])), ("tolerance", fl(40.0)), ("feather", fl(30.0))]),
        ("luma_key", vec![("threshold", fl(80.0)), ("cutoff", fl(20.0))]),
        // the green key thins part of the ramp and removes none of it: no spill to suppress either
        ("ultra_key", vec![("key_color", colour(SCREEN))]),
        ("ultra_key", vec![("key_color", colour(SCREEN)), ("setting", ParamValue::Choice(3)), ("spill", fl(0.0))]),
    ] {
        let pair = render(&bright, Some((effect, &params)));
        let d = worst(&one, &pair, |_, _| true);
        assert!(d <= 1.0, "{effect} {params:?}: {d} steps");
    }
}
