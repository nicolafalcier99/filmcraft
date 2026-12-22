//! Motion blur of keyframed moves: the shutters of the Transform effect and of a clip's own Motion.

use super::*;
use filmcraft_geom::Vec2;
use filmcraft_media::generators::GeneratorSource;
use filmcraft_media::{Generator, MediaSource};
use filmcraft_project::graphic::new_shape_layer;
use filmcraft_project::{ClipId, EffectInstance, Keyframe, Label, MediaClip, MediaRef, Param, SequenceSettings, TrackKind, find_effect};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, TimeRange};

const R: FrameRate = FrameRate::FPS_24;

struct Scene {
    p: Project,
    seq: ItemId,
    map: SourceMap,
}

fn scene(tracks: usize) -> Scene {
    let mut p = Project::new("blur");
    let seq = p.new_sequence("s", SequenceSettings { width: 320, height: 180, frame_rate: R, ..Default::default() }, tracks, 0, None);
    Scene { p, seq, map: SourceMap::default() }
}

impl Scene {
    /// A matte of one colour, `w` × `h`.
    fn matte(&mut self, color: [f32; 4], w: u32, h: u32) -> ItemId {
        let g = GeneratorSource::new(Generator::ColorMatte { color }, w, h, R, Tick(100 * TICKS_PER_SECOND));
        let clip = MediaClip {
            media: MediaRef::Generator(g.generator.clone()),
            info: g.info().clone(),
            interpret: Default::default(),
            mark_in: None,
            mark_out: None,
            markers: vec![],
            offline: false,
            proxy: None,
            proxy_made_from: None,
            identity: None,
            last_read: None,
        };
        let id = self.p.add_item("matte", Label::Iris, ItemKind::Media(Box::new(clip)), None);
        self.map.0.insert(id, Arc::new(g) as SharedSource);
        id
    }

    /// `item` on `track` for 48 frames from the start of the sequence.
    fn place(&mut self, track: usize, item: ItemId) -> ClipId {
        let ti = self.p.make_track_item(item, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, R.tick_of(48)), R).unwrap();
        let id = ti.id;
        let s = self.p.sequence_mut(self.seq).unwrap();
        s.video_tracks[track].items.push(ti);
        s.video_tracks[track].sort();
        id
    }

    fn clip(&mut self, c: ClipId) -> &mut TrackItem {
        self.p.sequence_mut(self.seq).unwrap().find_item_mut(c).unwrap().1
    }

    fn clip_ref(&self, c: ClipId) -> &TrackItem {
        self.p.sequence(self.seq).unwrap().find_item(c).unwrap().1
    }

    fn at(&self, frame: i64) -> Image {
        render_sequence(&self.p, self.seq, R.tick_of(frame), RenderOptions::default(), &self.map)
    }
}

/// Keyframes of a point that goes evenly through `(frame of the media, x)`.
fn slide(keys: &[(i64, f64)]) -> Param {
    let mut p = Param::new(ParamValue::Vec2(Vec2::new(keys[0].1, 90.0)));
    p.keyframes = keys.iter().map(|&(f, x)| Keyframe::new(R.tick_of(f), ParamValue::Vec2(Vec2::new(x, 90.0)))).collect();
    p
}

/// Transform that narrows the picture to a column and slides it, its own shutter open for 180°.
fn sliding_transform(keys: &[(i64, f64)]) -> EffectInstance {
    let mut e = find_effect("transform").unwrap().instance();
    e.params.insert("uniform_scale".into(), Param::new(ParamValue::Bool(false)));
    e.params.insert("scale_width".into(), Param::new(ParamValue::Float(5.0)));
    e.params.insert("shutter_override".into(), Param::new(ParamValue::Bool(true)));
    e.params.insert("position".into(), slide(keys));
    e
}

fn largest_difference(a: &Image, b: &Image) -> f32 {
    assert_eq!((a.w, a.h), (b.w, b.h));
    a.px.iter().zip(&b.px).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

/// The columns of the middle row that are partly covered.
fn partly_covered(img: &Image) -> usize {
    (0..img.w).filter(|&x| (0.02..0.98).contains(&img.get(x, img.h / 2)[3])).count()
}

/// The clip of a scene with one sliding Transform.
fn transform_scene(keys: &[(i64, f64)]) -> (Scene, ClipId) {
    let mut s = scene(1);
    let red = s.matte([1.0, 0.0, 0.0, 1.0], 320, 180);
    let c = s.place(0, red);
    s.clip(c).effects.insert(0, sliding_transform(keys));
    (s, c)
}

#[test]
fn a_transform_on_a_faster_clip_blurs_as_far_as_the_picture_moves() {
    // at 200 % the keyframes of 48 media frames pass in 24 frames of the sequence: the same picture as a clip at
    // 100 % whose keyframes are that close
    let (slow, _) = transform_scene(&[(0, 40.0), (24, 280.0)]);
    let (mut fast, c) = transform_scene(&[(0, 40.0), (48, 280.0)]);
    fast.clip(c).speed = 2.0;
    let (want, got) = (slow.at(12), fast.at(12));
    assert!(partly_covered(&want) >= 6, "10 px a frame at 180° smears both edges over 5 px: {}", partly_covered(&want));
    assert!(largest_difference(&want, &got) < 0.01, "{} columns partly covered, not {}", partly_covered(&got), partly_covered(&want));
}

#[test]
fn a_transform_held_still_by_a_frame_hold_is_sharp() {
    // Hold Filters stops the effects with the picture: nothing moves, so nothing blurs
    let (mut s, c) = transform_scene(&[(0, 40.0), (48, 280.0)]);
    let moving = partly_covered(&s.at(24));
    let it = s.clip(c);
    (it.frame_hold, it.hold_filters) = (Some(R.tick_of(24)), true);
    let held = partly_covered(&s.at(24));
    assert!(held <= 2 && moving > held, "{held} columns partly covered in the hold, {moving} while it moves");
    // without it the effects go on over the held picture
    s.clip(c).hold_filters = false;
    assert_eq!(partly_covered(&s.at(24)), moving);
}

#[test]
fn a_transform_on_a_reversed_clip_blurs_like_the_same_move_the_other_way() {
    let (there, _) = transform_scene(&[(0, 280.0), (48, 40.0)]);
    let (mut back, c) = transform_scene(&[(0, 40.0), (48, 280.0)]);
    back.clip(c).reverse = true;
    assert!(largest_difference(&there.at(20), &back.at(20)) < 0.01);
}

// ------------------------------------------------------------------ Motion

/// Switch on the blur of a clip's Motion with the shutter open for `angle` degrees.
fn blur(it: &mut TrackItem, angle: f64) {
    let m = it.effect_mut("motion").unwrap();
    m.params.insert("motion_blur".into(), Param::new(ParamValue::Bool(true)));
    m.params.insert("shutter_angle".into(), Param::new(ParamValue::Float(angle)));
}

fn motion(it: &mut TrackItem, param: &str, p: Param) {
    it.effect_mut("motion").unwrap().params.insert(param.into(), p);
}

fn ramp(keys: &[(i64, f64)]) -> Param {
    let mut p = Param::new(ParamValue::Float(keys[0].1));
    p.keyframes = keys.iter().map(|&(f, v)| Keyframe::new(R.tick_of(f), ParamValue::Float(v))).collect();
    p
}

/// The same scene with every Motion shutter closed.
fn sharp(s: &Scene) -> Scene {
    let mut p = s.p.clone();
    let ids: Vec<ItemId> = p.sequences().map(|i| i.id).collect();
    for id in ids {
        for it in p.sequence_mut(id).unwrap().video_tracks.iter_mut().flat_map(|t| &mut t.items) {
            for param in ["motion_blur", "shutter_angle"] {
                it.effect_mut("motion").unwrap().params.remove(param);
            }
        }
    }
    Scene { p, seq: s.seq, map: s.map.clone() }
}

/// What a shutter open for `angle` degrees sees around `frame`: the mean of `n` sharp pictures, evenly spread in time.
fn mean_of_sharp(s: &Scene, frame: i64, angle: f64, n: usize) -> Image {
    let s = sharp(s);
    let open = R.frame_duration().0 as f64 * angle / 360.0;
    let mut sum = Image::new(320, 180);
    for i in 0..n {
        let k = (i as f64 + 0.5) / n as f64 - 0.5;
        let one = render_sequence(&s.p, s.seq, R.tick_of(frame) + Tick((k * open).round() as i64), RenderOptions::default(), &s.map);
        sum.px.iter_mut().zip(&one.px).for_each(|(a, b)| *a += b / n as f32);
    }
    sum
}

/// The scene at `frame` is the mean of its sharp pictures while the shutter is open, and not the sharp picture.
fn assert_blurred(s: &Scene, frame: i64, angle: f64, within: f32) {
    let got = s.at(frame);
    let off = largest_difference(&got, &mean_of_sharp(s, frame, angle, 64));
    assert!(off < within, "{off} off the mean of the sharp pictures");
    let moved = largest_difference(&got, &sharp(s).at(frame));
    assert!(moved > 0.1, "only {moved} off the sharp picture: not blurred");
}

/// A red column `w` pixels wide that slides through `keys`.
fn column(w: u32, keys: &[(i64, f64)]) -> (Scene, ClipId) {
    let mut s = scene(2);
    let red = s.matte([1.0, 0.0, 0.0, 1.0], w, 180);
    let c = s.place(0, red);
    motion(s.clip(c), "position", slide(keys));
    (s, c)
}

#[test]
fn a_sliding_clip_draws_one_even_smear() {
    // 64 px a frame, half a frame of shutter: 32 px of smear, the column's 2 px of light spread over them
    let (mut s, c) = column(2, &[(0, 32.0), (4, 288.0)]);
    blur(s.clip(c), 180.0);
    let img = s.at(2);
    let row: Vec<f32> = (0..img.w).map(|x| img.get(x, 90)[3]).collect();
    let light: f32 = row.iter().sum();
    assert!((light - 2.0).abs() < 0.02, "{light}");
    let smear = &row[160 - 14..160 + 14];
    let (low, high) = smear.iter().fold((f32::MAX, 0.0f32), |(l, h), &v| (l.min(v), h.max(v)));
    assert!(low > 0.05 && high < 0.07, "an even smear, not copies: {low} to {high}");
    assert!(row[160 - 20] == 0.0 && row[160 + 20] == 0.0, "nothing outside the shutter's way");
}

#[test]
fn a_motion_shutter_leaves_a_clip_that_does_not_move_as_it_is() {
    for keys in [&[(0, 100.0)][..], &[(0, 100.0), (4, 100.0)], &[(0, 32.0), (4, 100.0), (40, 100.0), (44, 32.0)]] {
        let (mut s, c) = column(30, keys);
        motion(s.clip(c), "rotation", ramp(&[(0, 12.0)]));
        let before = s.at(20);
        blur(s.clip(c), 360.0);
        assert_eq!(s.at(20).px, before.px, "{keys:?}");
    }
    // closed, or switched off
    let (mut s, c) = column(30, &[(0, 32.0), (4, 288.0)]);
    let before = s.at(2);
    blur(s.clip(c), 0.0);
    assert_eq!(s.at(2).px, before.px, "a closed shutter");
    blur(s.clip(c), 180.0);
    motion(s.clip(c), "motion_blur", Param::new(ParamValue::Bool(false)));
    assert_eq!(s.at(2).px, before.px, "switched off");
}

#[test]
fn a_motion_shutter_sees_scale_rotation_anchor_and_eased_moves() {
    let moves: [(&str, Param); 3] =
        [("scale", ramp(&[(0, 20.0), (8, 180.0)])), ("rotation", ramp(&[(0, 0.0), (8, 240.0)])), ("anchor", slide(&[(0, 0.0), (8, 100.0)]))];
    for (param, p) in moves {
        let mut s = scene(1);
        let red = s.matte([1.0, 0.0, 0.0, 1.0], 100, 60);
        let c = s.place(0, red);
        motion(s.clip(c), param, p);
        blur(s.clip(c), 180.0);
        assert_blurred(&s, 5, 180.0, 0.06);
    }
    // through the real curve: fast in the middle of an ease, slow at its ends
    let (mut s, c) = column(20, &[(0, 32.0), (12, 288.0)]);
    for k in &mut s.clip(c).effect_mut("motion").unwrap().param_mut("position").unwrap().keyframes {
        k.interp = filmcraft_project::Interpolation::Bezier;
    }
    blur(s.clip(c), 360.0);
    assert_blurred(&s, 6, 360.0, 0.06);
}

#[test]
fn a_motion_shutter_sees_whole_turns_and_keyframes_inside_it() {
    // one turn a frame: the corners go once round and are back where they were
    let mut s = scene(1);
    let red = s.matte([1.0, 0.0, 0.0, 1.0], 100, 10);
    let c = s.place(0, red);
    motion(s.clip(c), "rotation", ramp(&[(0, 0.0), (4, 4.0 * 360.0)]));
    blur(s.clip(c), 360.0);
    assert_blurred(&s, 2, 360.0, 0.06);
    // aside and back within an eighth of the shutter
    let (mut s, c) = column(20, &[(0, 100.0)]);
    let frame = R.frame_duration().0;
    let key = |part: f64, x: f64| Keyframe::new(R.tick_of(6) + Tick((frame as f64 * part) as i64), ParamValue::Vec2(Vec2::new(x, 90.0)));
    s.clip(c).effect_mut("motion").unwrap().param_mut("position").unwrap().keyframes = vec![key(0.01, 100.0), key(0.06, 160.0), key(0.11, 100.0)];
    blur(s.clip(c), 360.0);
    assert_ne!(s.at(6).px, sharp(&s).at(6).px);
}

#[test]
fn a_motion_shutter_follows_speed_reverse_and_frame_hold() {
    // slow moves of 3 to 11 px, so few samples: each edge is a stair of as many steps
    let keys = [(0, 32.0), (48, 288.0)];
    // the reversed fast clip passes its keyframes in its last frames
    for (speed, reverse, frame) in [(2.0, false, 11), (0.5, false, 11), (1.0, true, 11), (2.0, true, 36)] {
        let (mut s, c) = column(20, &keys);
        let it = s.clip(c);
        (it.speed, it.reverse) = (speed, reverse);
        blur(it, 360.0);
        assert_blurred(&s, frame, 360.0, 0.12);
    }
    // the effects go on over a held picture, unless Hold Filters stops them with it
    let (mut s, c) = column(20, &keys);
    s.clip(c).frame_hold = Some(R.tick_of(10));
    blur(s.clip(c), 360.0);
    assert_blurred(&s, 11, 360.0, 0.12);
    s.clip(c).hold_filters = true;
    assert_eq!(s.at(11).px, sharp(&s).at(11).px, "nothing moves, so nothing blurs");
}

#[test]
fn a_very_fast_clip_keeps_its_smear_even_up_to_the_edge_of_the_frame() {
    // 4000 px a frame at 360°: the samples are capped 21 px apart, and spread over the gap between them
    let (mut s, c) = column(40, &[(0, -4000.0), (2, 4000.0)]);
    blur(s.clip(c), 360.0);
    let img = s.at(1);
    let row: Vec<f32> = (0..img.w).map(|x| img.get(x, 90)[3]).collect();
    let want = 40.0 / 4000.0;
    assert!(row.iter().all(|v| (v - want).abs() < want * 0.1), "{row:?}");
}

#[test]
fn a_blurred_clip_keeps_its_opacity_blend_mode_and_masks() {
    let (mut s, c) = column(60, &[(0, 32.0), (4, 288.0)]);
    let below = s.matte([0.2, 0.6, 0.9, 1.0], 320, 180);
    // the moving clip on top of a still one
    let mut moving = s.p.sequence_mut(s.seq).unwrap().video_tracks[0].items.remove(0);
    moving.effect_mut("opacity").unwrap().params.insert("opacity".into(), Param::new(ParamValue::Float(60.0)));
    s.p.sequence_mut(s.seq).unwrap().video_tracks[1].items.push(moving);
    s.place(0, below);
    blur(s.clip(c), 180.0);
    assert_blurred(&s, 2, 180.0, 0.03);
    // a mask cuts the clip before Motion moves it, so its edge moves too
    let mask = filmcraft_project::Mask::new("m", filmcraft_project::MaskPath::ellipse(Vec2::new(30.0, 90.0), Vec2::new(20.0, 40.0)));
    s.clip(c).effect_mut("opacity").unwrap().masks.push(mask);
    assert_blurred(&s, 2, 180.0, 0.03);
    // every blend mode mixes the one blurred picture, as it does a sharp one: Dissolve aside, which draws a pattern
    let layer = {
        let mut alone = Scene { p: s.p.clone(), seq: s.seq, map: s.map.clone() };
        alone.p.sequence_mut(alone.seq).unwrap().video_tracks[0].items.clear();
        alone.at(2)
    };
    let below = {
        let mut alone = Scene { p: s.p.clone(), seq: s.seq, map: s.map.clone() };
        alone.p.sequence_mut(alone.seq).unwrap().video_tracks[1].items.clear();
        alone.at(2)
    };
    for mode in [Blend::Multiply, Blend::Screen, Blend::LinearDodge] {
        let index = (0..filmcraft_project::effect::BLEND_MODES.len() as u32).find(|&i| Blend::from_index(i) == mode).unwrap();
        s.clip(c).effect_mut("opacity").unwrap().params.insert("blend".into(), Param::new(ParamValue::Choice(index)));
        let mut want = below.clone();
        crate::blend::composite(&mut want, &layer, 1.0, mode);
        assert!(largest_difference(&s.at(2), &want) < 0.01, "{mode:?}");
    }
}

#[test]
fn a_nested_sequence_blurs_inside_and_outside() {
    let (mut s, c) = column(40, &[(0, 60.0), (8, 260.0)]);
    blur(s.clip(c), 180.0);
    let outer = s.p.new_sequence("outer", SequenceSettings { width: 320, height: 180, frame_rate: R, ..Default::default() }, 1, 0, None);
    let inner = std::mem::replace(&mut s.seq, outer);
    let nest = s.place(0, inner);
    // the clip inside moves, the nest shows it as it is
    assert_blurred(&s, 4, 180.0, 0.06);
    // the nest moves too, and blurs what it shows: a column that already is blurred
    motion(s.clip(nest), "position", slide(&[(0, 160.0), (8, 260.0)]));
    let still = s.at(4);
    blur(s.clip(nest), 180.0);
    assert!(partly_covered(&s.at(4)) > partly_covered(&still));
}

#[test]
fn a_moving_graphic_keeps_what_lies_outside_its_own_frame() {
    // a shape, half of it past the graphic's own frame, sliding in
    let mut s = scene(1);
    let g = s.p.add_item("G", Label::Rose, ItemKind::Graphic { width: 320, height: 180, rate: R }, None);
    let c = s.place(0, g);
    s.clip(c).effects.push(new_shape_layer(0, Vec2::new(320.0, 90.0), Vec2::new(200.0, 60.0), vec![]));
    motion(s.clip(c), "position", slide(&[(0, 160.0), (4, -160.0)]));
    let whole = s.at(2);
    assert!(whole.get(230, 90)[3] > 0.9, "the part outside the graphic's frame shows without blur");
    blur(s.clip(c), 180.0);
    assert_blurred(&s, 2, 180.0, 0.06);
    // and growing, it stays as fine as its largest picture
    motion(s.clip(c), "scale", ramp(&[(0, 50.0), (4, 400.0)]));
    assert_blurred(&s, 2, 180.0, 0.06);
}

#[test]
fn a_moving_adjustment_layer_has_a_blurred_edge() {
    let mut s = scene(2);
    let red = s.matte([1.0, 0.0, 0.0, 1.0], 320, 180);
    s.place(0, red);
    let a = s.p.add_item("A", Label::Lavender, ItemKind::AdjustmentLayer { width: 320, height: 180, rate: R, duration: R.tick_of(48) }, None);
    let c = s.place(1, a);
    s.clip(c).effects.insert(0, find_effect("invert").unwrap().instance());
    motion(s.clip(c), "position", slide(&[(0, 160.0), (4, 416.0)]));
    blur(s.clip(c), 180.0);
    assert_blurred(&s, 2, 180.0, 0.06);
}

#[test]
fn the_plan_for_the_graphics_card_draws_the_same_blur() {
    let caps = crate::plan::DeviceCaps::ALL;
    let check = |s: &Scene, what: &str| {
        for scale in [1.0, 0.5] {
            let opts = RenderOptions { scale, ..Default::default() };
            let want = render_sequence(&s.p, s.seq, R.tick_of(2), opts, &s.map);
            let plan = crate::plan::plan_frame(&s.p, s.seq, R.tick_of(2), opts, caps, &s.map);
            let off = largest_difference(&crate::plan::execute_cpu(&plan), &want);
            assert!(off < 0.01, "{what} at {scale}: {off}");
        }
    };
    let (mut s, c) = column(40, &[(0, 32.0), (4, 288.0)]);
    blur(s.clip(c), 180.0);
    let blue = s.matte([0.0, 0.2, 1.0, 1.0], 320, 180);
    let top = s.place(1, blue);
    s.clip(top).effect_mut("opacity").unwrap().params.insert("opacity".into(), Param::new(ParamValue::Float(40.0)));
    check(&s, "a clip under another");
    s.clip(top).effect_mut("opacity").unwrap().params.insert("blend".into(), Param::new(ParamValue::Choice(3)));
    check(&s, "under a blend mode");
    s.clip(c).effects.insert(0, find_effect("horizontal_flip").unwrap().instance());
    check(&s, "with an effect");
    let g = s.p.add_item("G", Label::Rose, ItemKind::Graphic { width: 320, height: 180, rate: R }, None);
    let g = s.p.make_track_item(g, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, R.tick_of(48)), R).unwrap();
    s.p.sequence_mut(s.seq).unwrap().video_tracks[1].items = vec![g];
    let g = s.p.sequence(s.seq).unwrap().video_tracks[1].items[0].id;
    s.clip(g).effects.push(new_shape_layer(0, Vec2::new(160.0, 90.0), Vec2::new(200.0, 60.0), vec![]));
    motion(s.clip(g), "scale", ramp(&[(0, 10.0), (4, 90.0)]));
    blur(s.clip(g), 180.0);
    check(&s, "a graphic");
    let nested = s.seq;
    s.seq = s.p.new_sequence("outer", SequenceSettings { width: 320, height: 180, frame_rate: R, ..Default::default() }, 1, 0, None);
    s.place(0, nested);
    check(&s, "in a nested sequence");
}

#[test]
fn a_blurred_clip_dissolves_like_a_sharp_one() {
    let (mut s, c) = column(60, &[(0, 32.0), (4, 288.0)]);
    blur(s.clip(c), 180.0);
    let alone = s.at(2);
    let tr = filmcraft_project::Transition {
        id: filmcraft_project::TransitionId(900),
        effect: find_effect("cross_dissolve").unwrap().instance(),
        start: Tick::ZERO,
        duration: R.tick_of(4),
        from: None,
        to: Some(c),
        align: Default::default(),
        reverse: false,
    };
    s.p.sequence_mut(s.seq).unwrap().video_tracks[0].transitions.push(tr);
    let half = s.at(2);
    let off = half.px.iter().zip(&alone.px).map(|(h, a)| (h - a * 0.5).abs()).fold(0.0, f32::max);
    assert!(off < 0.01, "{off}");
}

#[test]
fn a_transform_and_motion_can_both_blur() {
    let (mut s, c) = transform_scene(&[(0, 120.0), (48, 200.0)]);
    let one = partly_covered(&s.at(24));
    motion(s.clip(c), "position", slide(&[(0, 40.0), (48, 280.0)]));
    assert_eq!(partly_covered(&s.at(24)), one, "Motion's shutter is still closed");
    blur(s.clip(c), 180.0);
    assert!(partly_covered(&s.at(24)) > one);
}

#[test]
fn previews_are_named_for_the_motion_shutter_only_where_it_draws() {
    let hash = |s: &Scene| crate::preview::video_segments(&s.p, s.seq)[0].hash.clone();
    let (mut s, c) = column(20, &[(0, 32.0), (4, 288.0)]);
    let plain = hash(&s);
    blur(s.clip(c), 180.0);
    let blurred = hash(&s);
    assert_ne!(blurred, plain);
    blur(s.clip(c), 90.0);
    assert_ne!(hash(&s), blurred, "another shutter angle is another picture");
    blur(s.clip(c), 0.0);
    assert_eq!(hash(&s), plain, "a closed shutter draws as before");
    blur(s.clip(c), 180.0);
    motion(s.clip(c), "motion_blur", Param::new(ParamValue::Bool(false)));
    assert_eq!(hash(&s), plain, "so does one that is switched off");
    let (mut s, c) = column(20, &[(0, 32.0)]);
    let plain = hash(&s);
    blur(s.clip(c), 180.0);
    assert_eq!(hash(&s), plain, "and one over a clip that does not move");
}

#[test]
fn a_fast_blurred_clip_is_marked_for_rendering() {
    let cost = |angle: Option<f64>, to: f64| {
        let (mut s, c) = column(320, &[(0, 0.0), (48, to)]);
        s.p.sequence_mut(s.seq).unwrap().settings.width = 1920;
        s.p.sequence_mut(s.seq).unwrap().settings.height = 1080;
        if let Some(angle) = angle {
            blur(s.clip(c), angle);
        }
        crate::preview::video_segments(&s.p, s.seq)[0].cost_ms
    };
    let (none, slow, fast) = (cost(None, 14_400.0), cost(Some(180.0), 96.0), cost(Some(180.0), 14_400.0));
    assert!(none < slow && slow < fast, "sharp {none} ms, slow {slow} ms, fast {fast} ms");
}

/// `cargo test -p filmcraft-render --release -- --ignored motion_blur_times --nocapture`: what a blurred frame costs.
#[test]
#[ignore = "a measurement, not a check"]
fn motion_blur_times() {
    let (w, h) = (1920u32, 1080u32);
    // the fastest of nine frames: what else the machine does only makes a frame slower
    let time = |travel: f64, param: &str, angle: Option<f64>, scale: f32| {
        let mut s = scene(1);
        let q = s.p.sequence_mut(s.seq).unwrap();
        (q.settings.width, q.settings.height) = (w, h);
        let clip = s.matte([0.8, 0.3, 0.1, 1.0], w, h);
        let c = s.place(0, clip);
        let keys = [(0i64, 0.0f64), (40, 40.0 * travel)];
        match param {
            "position" => motion(s.clip(c), param, slide(&keys.map(|(f, x)| (f, x + 960.0 - 20.0 * travel)))),
            _ => motion(s.clip(c), param, ramp(&keys.map(|(f, v)| (f, v / 1000.0 + 100.0)))),
        }
        if let Some(angle) = angle {
            blur(s.clip(c), angle);
        }
        let opts = RenderOptions { scale, ..Default::default() };
        let mut ms: Vec<f64> = (16..25)
            .map(|f| {
                let start = std::time::Instant::now();
                std::hint::black_box(render_sequence(&s.p, s.seq, R.tick_of(f), opts, &s.map));
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        let samples = motion_blur::Shutter::new(&s.p, s.p.sequence(s.seq).unwrap(), s.clip_ref(c), R.tick_of(20), opts).map_or(1, |x| x.samples());
        (ms[0], samples)
    };
    for scale in [1.0, 0.5] {
        println!("scale {scale}: sharp {:.1} ms", time(20.0, "position", None, scale).0);
        for travel in [4.0, 20.0, 80.0, 200.0, 380.0, 1000.0] {
            let (ms, n) = time(travel, "position", Some(180.0), scale);
            println!("scale {scale}: slide {travel} px a frame, {n} samples: {ms:.1} ms");
        }
        let (ms, n) = time(3000.0, "scale", Some(180.0), scale);
        println!("scale {scale}: zoom of 3 % a frame, {n} samples: {ms:.1} ms");
        let (ms, n) = time(5000.0, "rotation", Some(180.0), scale);
        println!("scale {scale}: turn of 5 degrees a frame, {n} samples: {ms:.1} ms");
    }
}

/// A Position whose X and Y have their own keyframes smears like the same move with one set for both: each shutter looks
/// at the keyframes inside it, and the preview's cost counts the frames beside them.
#[test]
fn separated_x_and_y_blur_like_the_same_linked_move() {
    // out and back within a tenth of a frame, which only the keyframes tell
    let point = |x: f64| ParamValue::Vec2(Vec2::new(x, 90.0));
    let near = |tenths: i64| Tick(R.tick_of(10).0 + R.frame_duration().0 * tenths / 100);
    let linked =
        Param::animated(point(60.0), vec![Keyframe::new(near(-3), point(60.0)), Keyframe::new(near(1), point(260.0)), Keyframe::new(near(5), point(60.0))]);
    let mut apart = linked.clone();
    assert!(apart.separate());
    let of_transform = |position: &Param| {
        let (mut s, c) = transform_scene(&[(0, 60.0), (10, 60.0)]);
        s.clip(c).effects.iter_mut().find(|e| e.effect == "transform").unwrap().params.insert("position".into(), position.clone());
        s
    };
    let of_motion = |position: &Param| {
        let (mut s, c) = column(20, &[(0, 60.0), (10, 60.0)]);
        blur(s.clip(c), 180.0);
        motion(s.clip(c), "position", position.clone());
        let it = s.clip_ref(c);
        (preview::keyframe_frames(it, it.effect("motion").unwrap(), R), s)
    };
    assert!(largest_difference(&of_transform(&linked).at(10), &of_transform(&apart).at(10)) < 1e-4, "Transform's shutter");
    let ((frames, linked), (frames_apart, apart)) = (of_motion(&linked), of_motion(&apart));
    assert!(largest_difference(&linked.at(10), &apart.at(10)) < 1e-4, "Motion's shutter");
    assert_eq!(frames, frames_apart);
}
