//! Graphic (title) clips and adjustment layers have no equivalent in the interchange formats. An
//! export used to lose them without a word (FCP7 XML, OTIO, EDL) or with a line that named
//! nothing (FCPXML, AAF): every such clip is now named in the export report.

use crate::support;

use filmcraft_interchange::{ExportOptions, Format, Report, export, export_edl_per_track, import};
use filmcraft_media::Generator;
use filmcraft_project::{ClipId, Interpolation, ItemId, ItemKind, Label, Param, ParamValue, Project, TrackKind, find_effect};
use filmcraft_time::{FrameRate, Tick, TimeRange};
use support::*;

const RATE: FrameRate = FrameRate::FPS_24;

/// V1: a media clip (frames 0–48) and an adjustment layer (48–72); V2: a title (12–36).
fn project_with_a_title() -> (Project, ItemId) {
    let mut p = Project::new("Titles");
    let s = sequence(&mut p, "Cut", RATE, false);
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let graphic = p.add_item("Graphic", Label::Rose, ItemKind::Graphic { width: 1920, height: 1080, rate: RATE }, None);
    let layer =
        p.add_item("Adjustment Layer", Label::Iris, ItemKind::AdjustmentLayer { width: 1920, height: 1080, rate: RATE, duration: RATE.tick_of(240) }, None);
    clip(&mut p, s, TrackKind::Video, 0, a, 0..48, 0);
    let adj = clip(&mut p, s, TrackKind::Video, 0, layer, 48..48 + (24), 0);
    let title = clip(&mut p, s, TrackKind::Video, 1, graphic, 12..12 + (24), 0);
    let q = p.sequence_mut(s).unwrap();
    let (_, t) = q.find_item_mut(title).unwrap();
    t.name = "Opening \"line\"".into();
    let mut text = find_effect("graphic_text").unwrap().instance();
    text.params.get_mut("text").unwrap().value = ParamValue::Text("Opening line".into());
    t.effects.push(text);
    q.find_item_mut(adj).unwrap().1.name = "Grade".into();
    q.check().unwrap();
    (p, s)
}

fn export_report(p: &Project, s: ItemId, format: Format) -> (Vec<u8>, Report) {
    export(p, s, format, &ExportOptions::default()).unwrap_or_else(|e| panic!("{format:?}: {e}"))
}

const TITLE: &str = "graphic clip \"Opening \"line\"\" at frame 12";
const LAYER: &str = "adjustment layer \"Grade\" at frame 48";

#[test]
fn every_format_names_the_title_and_the_adjustment_layer_it_cannot_carry() {
    let (p, s) = project_with_a_title();
    for format in [Format::Fcp7Xml, Format::Fcpxml, Format::Otio, Format::Aaf] {
        let (_, report) = export_report(&p, s, format);
        for clip in [TITLE, LAYER] {
            let named: Vec<_> = report.warnings().filter(|e| e.message.starts_with(clip)).collect();
            assert_eq!(named.len(), 1, "{format:?} names {clip} once, as a warning: {report}");
            assert_eq!(named[0].count, 1);
        }
    }
    // an EDL holds one video track: V1 by default (the layer), V2 when asked (the title)
    let (_, report) = export_report(&p, s, Format::Edl);
    assert!(report.mentions(LAYER) && !report.mentions(TITLE), "{report}");
    let mut opts = ExportOptions::default();
    opts.edl.video_track = Some(1);
    let (_, report) = export(&p, s, Format::Edl, &opts).unwrap();
    assert!(report.mentions(TITLE), "{report}");
}

#[test]
fn two_titles_are_two_report_lines() {
    let (mut p, s) = project_with_a_title();
    let graphic = p.items.values().find(|i| matches!(i.kind, ItemKind::Graphic { .. })).map(|i| i.id).unwrap();
    let second = clip(&mut p, s, TrackKind::Video, 1, graphic, 40..40 + (10), 0);
    p.sequence_mut(s).unwrap().find_item_mut(second).unwrap().1.name = "Closing".into();
    for format in [Format::Fcp7Xml, Format::Fcpxml, Format::Otio, Format::Aaf] {
        let (_, report) = export_report(&p, s, format);
        assert!(report.mentions(TITLE) && report.mentions("graphic clip \"Closing\" at frame 40"), "{format:?}: {report}");
    }
}

#[test]
fn a_sequence_without_such_clips_reports_nothing_about_them() {
    let mut p = Project::new("Plain");
    let s = sequence(&mut p, "Cut", RATE, false);
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    clip(&mut p, s, TrackKind::Video, 0, a, 0..48, 0);
    for format in [Format::Fcp7Xml, Format::Fcpxml, Format::Otio, Format::Edl, Format::Aaf] {
        let (_, report) = export_report(&p, s, format);
        assert!(!report.mentions("graphic clip") && !report.mentions("adjustment layer"), "{format:?}: {report}");
    }
}

/// What the report says happens is what happens: the written documents do not bring the title
/// back as a graphic.
#[test]
fn the_reports_match_what_an_import_gives_back() {
    let (p, s) = project_with_a_title();
    let graphics = |q: &Project| {
        q.sequences()
            .filter_map(|i| i.as_sequence())
            .flat_map(|q| q.all_tracks())
            .flat_map(|t| &t.items)
            .filter(|c| matches!(q.item(c.item).map(|i| &i.kind), Some(ItemKind::Graphic { .. })))
            .count()
    };
    assert_eq!(graphics(&p), 1);
    for format in [Format::Fcp7Xml, Format::Fcpxml, Format::Otio] {
        let (bytes, _) = export_report(&p, s, format);
        let (imported, _) = import(&bytes, format, None).unwrap_or_else(|e| panic!("{format:?}: {e}"));
        assert_eq!(graphics(&imported.project), 0, "{format:?}");
        let seq = only_seq(&imported);
        let names: Vec<String> = imported.project.sequence(seq).unwrap().video_tracks.iter().flat_map(|t| &t.items).map(|c| c.name.clone()).collect();
        // "not read back" (the XML formats) / "read back as offline media" (OTIO)
        assert_eq!(names.iter().any(|n| n.starts_with("Opening")), format == Format::Otio, "{format:?}: {names:?}");
    }
}

/// The FCP7 XML importer dropped a clip item whose `<file>` reference has no definition (which is
/// how the export writes a title) without a word: the import report names it.
#[test]
fn fcp7_import_reports_a_clip_item_whose_file_is_not_defined() {
    let (p, s) = project_with_a_title();
    let (bytes, _) = export_report(&p, s, Format::Fcp7Xml);
    let (imported, report) = import(&bytes, Format::Fcp7Xml, None).unwrap();
    for name in ["Opening \"line\"", "Grade"] {
        let line = format!("clip \"{name}\" refers to a file the document does not define; skipped");
        assert_eq!(report.warnings().filter(|e| e.message == line).count(), 1, "{report}");
    }
    let seq = imported.project.sequence(only_seq(&imported)).unwrap();
    let names: Vec<&str> = seq.video_tracks.iter().flat_map(|t| &t.items).map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["a.mov"], "the clip with media is imported as before");
    // a hand-written reference to a file id that is never defined
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<xmeml version="4"><sequence id="s"><name>Cut</name><duration>48</duration><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>
<media><video><track>
  <clipitem id="c1"><name>ghost</name><start>0</start><end>24</end><in>0</in><out>24</out><file id="nowhere"/></clipitem>
  <clipitem id="c2"><name>real</name><start>24</start><end>48</end><in>0</in><out>24</out><file id="f1"><name>real.mov</name><pathurl>real.mov</pathurl></file></clipitem>
</track></video></media></sequence></xmeml>"#;
    let (imported, report) = import(doc.as_bytes(), Format::Fcp7Xml, None).unwrap();
    assert!(report.mentions("clip \"ghost\" refers to a file the document does not define; skipped"), "{report}");
    assert!(!report.mentions("\"real\""), "{report}");
    assert_eq!(imported.project.sequence(only_seq(&imported)).unwrap().video_tracks[0].items.len(), 1);
    // a document whose files are all defined says nothing of the kind
    let mut plain = Project::new("Plain");
    let s = sequence(&mut plain, "Cut", RATE, false);
    let a = media(&mut plain, "/m/a.mov", true, true, RATE);
    clip(&mut plain, s, TrackKind::Video, 0, a, 0..48, 0);
    clip(&mut plain, s, TrackKind::Video, 0, a, 48..48 + (24), 0);
    let (bytes, _) = export_report(&plain, s, Format::Fcp7Xml);
    let (_, report) = import(&bytes, Format::Fcp7Xml, None).unwrap();
    assert!(!report.mentions("does not define"), "{report}");
}

/// An empty `ref` is not a valid IDREF: Final Cut Pro rejects the whole file. The adjustment layer
/// on V1 becomes a gap in the primary storyline; the connected title is left out (a `<gap>` can
/// only sit in a spine). The media clip still references its asset.
#[test]
fn fcpxml_has_no_empty_ref_for_a_title() {
    let (p, s) = project_with_a_title();
    let (bytes, report) = export_report(&p, s, Format::Fcpxml);
    let xml = String::from_utf8(bytes).unwrap();
    assert!(!xml.contains("ref=\"\""), "{xml}");
    assert!(!xml.contains("Opening"), "{xml}");
    assert_eq!(xml.matches("<gap name=\"Grade\" offset=").count(), 1, "{xml}");
    assert!(xml.contains("<asset-clip ref=\"r"), "{xml}");
    assert!(report.mentions(&format!("{TITLE} is not supported in FCPXML: it is left out")), "{report}");
    assert!(report.mentions(&format!("{LAYER} is not supported in FCPXML: it is written as a gap")), "{report}");
}

#[test]
fn an_xml_export_says_that_the_blur_of_a_moving_clip_is_left_out() {
    let (mut p, s) = project_with_a_title();
    let about_blur =
        |p: &Project, format: Format| export_report(p, s, format).1.warnings().filter(|e| e.message.contains("motion blur")).map(|e| e.count).sum::<u32>();
    let clip = p.sequence(s).unwrap().video_tracks[0].items[0].id;
    fn edit(p: &mut Project, s: ItemId, clip: filmcraft_project::ClipId, f: impl FnOnce(&mut filmcraft_project::EffectInstance)) {
        f(p.sequence_mut(s).unwrap().find_item_mut(clip).unwrap().1.effect_mut("motion").unwrap());
    }
    edit(&mut p, s, clip, |m| {
        m.params.insert("motion_blur".into(), filmcraft_project::Param::new(ParamValue::Bool(true)));
    });
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(about_blur(&p, format), 0, "{format:?}: a clip that does not move has no blur to lose");
    }
    edit(&mut p, s, clip, |m| {
        let scale = m.param_mut("scale").unwrap();
        scale.put_keyframe(RATE.tick_of(0), ParamValue::Float(100.0));
        scale.put_keyframe(RATE.tick_of(24), ParamValue::Float(150.0));
    });
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(about_blur(&p, format), 1, "{format:?}");
    }
    // a closed shutter blurs nothing, one that opens on the way does
    for (keys, lost) in [(&[0.0][..], 0), (&[0.0, 180.0][..], 1)] {
        edit(&mut p, s, clip, |m| {
            let mut angle = filmcraft_project::Param::new(ParamValue::Float(keys[0]));
            if keys.len() > 1 {
                for (i, v) in keys.iter().enumerate() {
                    angle.put_keyframe(RATE.tick_of(24 * i as i64), ParamValue::Float(*v));
                }
            }
            m.params.insert("shutter_angle".into(), angle);
        });
        for format in [Format::Fcp7Xml, Format::Fcpxml] {
            assert_eq!(about_blur(&p, format), lost, "{format:?}, angle {keys:?}");
        }
    }
    // OTIO keeps FilmCraft's own parameters
    let (bytes, report) = export_report(&p, s, Format::Otio);
    assert!(!report.mentions("motion blur"), "{report}");
    let (back, _) = import(&bytes, Format::Otio, None).unwrap();
    let kept = back.project.sequences().filter_map(|i| i.as_sequence()).flat_map(|q| &q.video_tracks).flat_map(|t| &t.items);
    let kept: Vec<_> = kept.filter_map(|it| it.effect("motion")?.param("motion_blur")).collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].value, ParamValue::Bool(true));
}

/// The XML formats have keyframes and their kind, no slopes and no X apart from Y: the export writes the move with one
/// set of keyframes and says what it leaves out. OTIO keeps FilmCraft's own curve.
#[test]
fn an_xml_export_says_that_the_shape_of_a_curve_is_left_out() {
    use filmcraft_project::Axis;
    let (mut p, s) = project_with_a_title();
    let about_curves =
        |p: &Project, format: Format| export_report(p, s, format).1.warnings().filter(|e| e.message.contains("curves")).map(|e| e.count).sum::<u32>();
    let clip = p.sequence(s).unwrap().video_tracks[0].items[0].id;
    fn position(p: &mut Project, s: ItemId, clip: filmcraft_project::ClipId) -> &mut filmcraft_project::Param {
        p.sequence_mut(s).unwrap().find_item_mut(clip).unwrap().1.effect_mut("motion").unwrap().param_mut("position").unwrap()
    }
    for (frame, x, y) in [(0, 100.0, 50.0), (12, 300.0, 60.0), (24, 900.0, 80.0)] {
        position(&mut p, s, clip).put_keyframe(RATE.tick_of(frame), ParamValue::Vec2(filmcraft_geom::Vec2::new(x, y)));
    }
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(about_curves(&p, format), 0, "{format:?}: a straight move is written as it is");
    }
    position(&mut p, s, clip).set_interpolation(1, Interpolation::Bezier);
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(about_curves(&p, format), 1, "{format:?}");
    }
    let apart = position(&mut p, s, clip);
    assert!(apart.separate());
    let still = apart.clone();
    assert_eq!(still.axis(Axis::X).unwrap().keyframes.len(), 3);
    for format in [Format::Fcp7Xml, Format::Fcpxml, Format::Otio] {
        assert_eq!(about_curves(&p, format), u32::from(format != Format::Otio), "{format:?}");
        let (bytes, _) = export_report(&p, s, format);
        let (back, _) = import(&bytes, format, None).unwrap();
        let clips = back.project.sequences().filter_map(|i| i.as_sequence()).flat_map(|q| &q.video_tracks).flat_map(|t| &t.items);
        let moved: Vec<_> = clips.filter_map(|it| it.effect("motion")?.param("position")).filter(|p| p.is_animated()).collect();
        assert_eq!(moved.len(), 1, "{format:?}: the move is still there");
        for frame in [0, 12, 24] {
            let (a, b) = (still.vec2_at(RATE.tick_of(frame)), moved[0].vec2_at(RATE.tick_of(frame)));
            assert!((a - b).length() < 0.1, "{format:?} {frame}: {a:?} {b:?}");
        }
        if format == Format::Otio {
            assert_eq!(moved[0], &still);
        }
    }
}

/// Another program that changes a keyframe in the exported file, its time, its value or how far a limb reaches, gets what
/// it wrote: the curve kept beside the keyframes is for keyframes that nobody has touched.
#[test]
fn a_keyframe_edited_in_an_exported_file_is_the_one_that_comes_in() {
    use serde_json::{Value, json};
    let (mut p, s) = project_with_a_title();
    let clip = p.sequence(s).unwrap().video_tracks[0].items[0].id;
    let scale = p.sequence_mut(s).unwrap().find_item_mut(clip).unwrap().1.effect_mut("motion").unwrap().param_mut("scale").unwrap();
    for (frame, value) in [(0, 50.0), (12, 80.0), (24, 60.0)] {
        scale.put_keyframe(RATE.tick_of(frame), ParamValue::Float(value));
    }
    scale.set_interpolation(1, Interpolation::Bezier);
    let scale = scale.clone();
    assert!(scale.keyframes[1].out_slope.is_some(), "the premise: a curve the shared keyframes leave out");
    let (bytes, _) = export_report(&p, s, Format::Otio);

    /// The keyframes of the Scale of the first Motion effect in `value` that has any, as other programs read them.
    fn keyframes(value: &mut Value) -> Option<&mut Vec<Value>> {
        let found = value.pointer("/params/scale/keyframes").and_then(Value::as_array).is_some_and(|keys| !keys.is_empty());
        if found {
            return value.pointer_mut("/params/scale/keyframes")?.as_array_mut();
        }
        match value {
            Value::Object(map) => map.values_mut().find_map(keyframes),
            Value::Array(list) => list.iter_mut().find_map(keyframes),
            _ => None,
        }
    }
    let come_in = |name: &str, new: Option<Value>| -> Param {
        let mut file: Value = serde_json::from_slice(&bytes).unwrap();
        if let Some(new) = new {
            let key = &mut keyframes(&mut file).expect("the keyframes")[1];
            assert!(key.get(name).is_some(), "{key}");
            key[name] = new;
        }
        let (back, _) = import(&serde_json::to_vec(&file).unwrap(), Format::Otio, None).unwrap();
        let clips = back.project.sequences().filter_map(|i| i.as_sequence()).flat_map(|q| &q.video_tracks).flat_map(|t| &t.items);
        clips.filter_map(|it| it.effect("motion")?.param("scale")).find(|p| p.is_animated()).expect("the move").clone()
    };
    assert_eq!(come_in("", None), scale, "untouched, the whole curve");
    let time = RATE.tick_of(15);
    assert_eq!(come_in("time", Some(json!(time.0))).keyframes[1].time, time);
    assert_eq!(come_in("out_influence", Some(json!(0.75))).keyframes[1].out_influence, 0.75);
    assert_eq!(come_in("in_influence", Some(json!(0.75))).keyframes[1].in_influence, 0.75);
}

#[test]
fn an_xml_export_counts_the_blurred_clips_of_the_nested_sequences_it_writes() {
    let (mut p, inner) = project_with_a_title();
    let motion = p.sequence_mut(inner).unwrap().video_tracks[0].items[0].effect_mut("motion").unwrap();
    motion.params.insert("motion_blur".into(), filmcraft_project::Param::new(ParamValue::Bool(true)));
    let scale = motion.param_mut("scale").unwrap();
    scale.put_keyframe(RATE.tick_of(0), ParamValue::Float(100.0));
    scale.put_keyframe(RATE.tick_of(24), ParamValue::Float(150.0));
    let outer = sequence(&mut p, "Outer", RATE, false);
    // nested once, then a second time: its clip is one clip
    for start in [0, 48] {
        clip(&mut p, outer, TrackKind::Video, 0, inner, start..start + 48, 0);
        for format in [Format::Fcp7Xml, Format::Fcpxml] {
            let report = export_report(&p, outer, format).1;
            let count: u32 = report.warnings().filter(|e| e.message.contains("motion blur")).map(|e| e.count).sum();
            assert_eq!(count, 1, "{format:?}: {report}");
        }
    }
}

#[test]
fn an_xml_export_counts_the_curves_of_the_nested_sequences_it_writes() {
    let (mut p, inner) = project_with_a_title();
    let motion = p.sequence_mut(inner).unwrap().video_tracks[0].items[0].effect_mut("motion").unwrap();
    let scale = motion.param_mut("scale").unwrap();
    for (frame, value) in [(0, 50.0), (12, 80.0), (24, 60.0)] {
        scale.put_keyframe(RATE.tick_of(frame), ParamValue::Float(value));
    }
    scale.set_interpolation(1, filmcraft_project::Interpolation::Bezier);
    let outer = sequence(&mut p, "Outer", RATE, false);
    // nested once, then a second time: its clip is one clip
    for start in [0, 48] {
        clip(&mut p, outer, TrackKind::Video, 0, inner, start..start + 48, 0);
        for format in [Format::Fcp7Xml, Format::Fcpxml] {
            let report = export_report(&p, outer, format).1;
            let count: u32 = report.warnings().filter(|e| e.message.contains("curves")).map(|e| e.count).sum();
            assert_eq!(count, 1, "{format:?}: {report}");
        }
    }
}

/// How many clips the export says lose the shape of a curve.
fn curve_count(p: &Project, s: ItemId, format: Format) -> u32 {
    export_report(p, s, format).1.warnings().filter(|e| e.message.contains("curves")).map(|e| e.count).sum()
}

/// How many clip elements of an XML export hold keyframes of their own: a clip written inside another one (a nest, a
/// connected clip) counts for itself.
fn written_curves(p: &Project, s: ItemId, format: Format) -> usize {
    let text = String::from_utf8(export_report(p, s, format).0).unwrap();
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&text, options).unwrap();
    let is_clip = |n: &roxmltree::Node| {
        matches!(n.tag_name().name(), "clipitem" | "generatoritem" | "asset-clip" | "ref-clip" | "mc-clip" | "clip" | "video" | "audio" | "title" | "gap")
            && n.parent().is_some_and(|parent| parent.tag_name().name() != "media")
    };
    let keys = doc.descendants().filter(|n| n.has_tag_name("keyframe"));
    keys.filter_map(|k| k.ancestors().find(is_clip)).map(|clip| clip.id()).collect::<std::collections::HashSet<_>>().len()
}

/// The report counts `clips` and the file holds the keyframes of as many.
fn assert_curves(p: &Project, s: ItemId, format: Format, clips: u32, why: &str) {
    assert_eq!(curve_count(p, s, format), clips, "{format:?}: {why}");
    assert_eq!(written_curves(p, s, format), clips as usize, "{format:?}, in the file: {why}");
}

/// Gives `param` of `effect` on a clip three keyframes, the middle one eased as `interp` says.
fn curve(p: &mut Project, s: ItemId, clip: ClipId, effect: &str, param: &str, interp: Interpolation) {
    let (_, it) = p.sequence_mut(s).unwrap().find_item_mut(clip).unwrap();
    let param = it.effect_mut(effect).unwrap().param_mut(param).unwrap();
    for (frame, value) in [(0, 1.0), (12, 5.0), (24, 2.0)] {
        param.put_keyframe(RATE.tick_of(frame), ParamValue::Float(value));
    }
    param.set_interpolation(1, interp);
}

/// A new sequence with one curved picture clip on V1.
fn curved_sequence(p: &mut Project, name: &str, media_item: ItemId) -> (ItemId, ClipId) {
    let s = sequence(p, name, RATE, false);
    let c = clip(p, s, TrackKind::Video, 0, media_item, 0..48, 0);
    curve(p, s, c, "motion", "scale", Interpolation::Bezier);
    (s, c)
}

#[test]
fn an_xml_export_counts_each_written_clip_once_whatever_the_nesting() {
    let mut p = Project::new("Nests");
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let (inner, inner_clip) = curved_sequence(&mut p, "Inner", a);
    let sound = clip(&mut p, inner, TrackKind::Audio, 0, a, 0..48, 0);
    curve(&mut p, inner, sound, "volume", "level", Interpolation::Bezier);
    let (middle, _) = curved_sequence(&mut p, "Middle", a);
    let (outer, _) = curved_sequence(&mut p, "Outer", a);
    let (unused, _) = curved_sequence(&mut p, "Unused", a);
    clip(&mut p, middle, TrackKind::Video, 1, inner, 0..48, 0);
    clip(&mut p, outer, TrackKind::Video, 1, middle, 0..48, 0);
    clip(&mut p, outer, TrackKind::Video, 2, inner, 0..48, 0);
    // switched off clips and tracks are written too, with their keyframes
    p.sequence_mut(inner).unwrap().find_item_mut(inner_clip).unwrap().1.enabled = false;
    p.sequence_mut(outer).unwrap().video_tracks[1].enabled = false;
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        // outer, middle, and the picture and the sound of inner
        assert_curves(&p, outer, format, 4, "nest in nest");
        assert_curves(&p, inner, format, 2, "what holds it is not written");
        assert_curves(&p, unused, format, 1, "a sequence nothing uses");
    }
    // a damaged project: the inner sequence holds the outer one again
    let back = p.make_track_item(outer, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, RATE.tick_of(48)), RATE).unwrap();
    p.sequence_mut(inner).unwrap().video_tracks[1].items.push(back);
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(curve_count(&p, outer, format), 4, "{format:?}: in a circle");
    }
}

#[test]
fn an_xml_export_counts_the_curves_of_every_angle_of_a_multi_camera_source() {
    let mut p = Project::new("Angles");
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let (source, _) = curved_sequence(&mut p, "Cameras", a);
    let second = clip(&mut p, source, TrackKind::Video, 1, a, 0..48, 0);
    curve(&mut p, source, second, "motion", "scale", Interpolation::Bezier);
    p.sequence_mut(source).unwrap().multicam = Some(Default::default());
    let outer = sequence(&mut p, "Outer", RATE, false);
    clip(&mut p, outer, TrackKind::Video, 0, source, 0..48, 0);
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_curves(&p, outer, format, 2, "every angle is in the file");
    }
}

/// A clip the writer leaves out is named on its own line: it has no curve in the file to lose the shape of.
#[test]
fn a_clip_that_is_not_written_is_not_counted_among_the_curves() {
    let (mut p, inner) = project_with_a_title();
    let graphic_clip = p.sequence(inner).unwrap().video_tracks[1].items[0].id;
    let layer_clip = p.sequence(inner).unwrap().video_tracks[0].items[1].id;
    let matte = generator(&mut p, "Matte", Generator::BlackVideo);
    let matte_clip = clip(&mut p, inner, TrackKind::Video, 2, matte, 0..24, 0);
    for c in [graphic_clip, layer_clip, matte_clip] {
        curve(&mut p, inner, c, "motion", "scale", Interpolation::Bezier);
    }
    let outer = sequence(&mut p, "Outer", RATE, false);
    clip(&mut p, outer, TrackKind::Video, 0, inner, 0..72, 0);
    // FCP7 XML writes them as clip items with their filters, FCPXML as a gap or not at all
    assert_curves(&p, outer, Format::Fcp7Xml, 3, "clip items without media");
    assert_curves(&p, outer, Format::Fcpxml, 0, "left out or a gap");

    // a clip shorter than a frame: FCP7 XML leaves it out, FCPXML keeps its time
    let mut p = Project::new("Slivers");
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let inner = sequence(&mut p, "Inner", RATE, false);
    let sliver = clip(&mut p, inner, TrackKind::Audio, 0, a, 0..1, 0);
    curve(&mut p, inner, sliver, "volume", "level", Interpolation::Bezier);
    let outer = sequence(&mut p, "Outer", RATE, false);
    clip(&mut p, outer, TrackKind::Video, 0, inner, 0..48, 0);
    p.sequence_mut(inner).unwrap().find_item_mut(sliver).unwrap().1.duration = Tick(RATE.tick_of(1).0 / 3);
    assert_curves(&p, outer, Format::Fcp7Xml, 0, "a sliver");
    assert_curves(&p, outer, Format::Fcpxml, 1, "a sliver");

    // the clip of a nested sequence stays in the file, however short, and so do its keyframes
    let mut p = Project::new("Short nest");
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let (inner, _) = curved_sequence(&mut p, "Inner", a);
    let outer = sequence(&mut p, "Outer", RATE, false);
    let nest = clip(&mut p, outer, TrackKind::Video, 0, inner, 0..1, 0);
    curve(&mut p, outer, nest, "motion", "scale", Interpolation::Bezier);
    p.sequence_mut(outer).unwrap().find_item_mut(nest).unwrap().1.duration = Tick(RATE.tick_of(1).0 / 3);
    assert_curves(&p, outer, Format::Fcp7Xml, 2, "a short nest");

    // the same through a subclip of the nested sequence
    let range = TimeRange::new(Tick::ZERO, RATE.tick_of(48));
    let part = p.add_item("Part", Label::Iris, ItemKind::Subclip { parent: inner, range, restrict_trims: false }, None);
    let outer = sequence(&mut p, "Outer of a part", RATE, false);
    let nest = clip(&mut p, outer, TrackKind::Video, 0, part, 0..1, 0);
    curve(&mut p, outer, nest, "motion", "scale", Interpolation::Bezier);
    p.sequence_mut(outer).unwrap().find_item_mut(nest).unwrap().1.duration = Tick(RATE.tick_of(1).0 / 3);
    assert_curves(&p, outer, Format::Fcp7Xml, 2, "a short subclip of a nest");

    // a frame of a faster nested sequence is shorter than one of the sequence around it, and is written
    let mut p = Project::new("Fast nest");
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let inner = sequence(&mut p, "Inner", FrameRate::FPS_60, false);
    let one = clip(&mut p, inner, TrackKind::Video, 0, a, 0..1, 0);
    curve(&mut p, inner, one, "motion", "scale", Interpolation::Bezier);
    let outer = sequence(&mut p, "Outer", RATE, false);
    clip(&mut p, outer, TrackKind::Video, 0, inner, 0..48, 0);
    assert_curves(&p, outer, Format::Fcp7Xml, 1, "one frame at 60 fps");
}

/// A new project with one picture clip whose Position has a straight move over `keys` frames.
fn moving_clip(keys: &[i64]) -> (Project, ItemId, ClipId) {
    let mut p = Project::new("Move");
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let s = sequence(&mut p, "Cut", RATE, false);
    let c = clip(&mut p, s, TrackKind::Video, 0, a, 0..48, 0);
    for &frame in keys {
        let place = filmcraft_geom::Vec2::new(100.0 + 10.0 * frame as f64, 50.0 + frame as f64);
        position(&mut p, s, c).put_keyframe(RATE.tick_of(frame), ParamValue::Vec2(place));
    }
    (p, s, c)
}

fn position(p: &mut Project, s: ItemId, clip: ClipId) -> &mut Param {
    p.sequence_mut(s).unwrap().find_item_mut(clip).unwrap().1.effect_mut("motion").unwrap().param_mut("position").unwrap()
}

/// X and Y apart lose nothing while both run straight through keyframes at the same times.
#[test]
fn a_separated_point_counts_when_x_and_y_have_keyframes_of_their_own() {
    let (mut p, s, c) = moving_clip(&[0, 12, 24]);
    assert!(position(&mut p, s, c).separate());
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(curve_count(&p, s, format), 0, "{format:?}: straight, at the same times");
    }
    position(&mut p, s, c).lanes_mut()[1].keyframes[1].time = RATE.tick_of(13);
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(curve_count(&p, s, format), 1, "{format:?}: Y at times of its own");
    }
}

/// An ease needs no slopes to be drawn (Ease In, Ease Out, the Bezier of an old project), and with X and Y apart it is counted.
#[test]
fn a_separated_point_counts_an_ease_without_slopes() {
    for interp in [Interpolation::EaseIn, Interpolation::EaseOut, Interpolation::Bezier] {
        let (mut p, s, c) = moving_clip(&[0, 24]);
        let point = position(&mut p, s, c);
        for k in &mut point.keyframes {
            k.interp = interp;
        }
        assert!(point.keyframes.iter().all(|k| k.in_slope.is_none() && k.out_slope.is_none()));
        assert!(point.separate());
        for format in [Format::Fcp7Xml, Format::Fcpxml] {
            assert_eq!(curve_count(&p, s, format), 1, "{format:?}: {interp:?}");
        }
        position(&mut p, s, c).lanes_mut()[0].keyframes[0].out_influence = 0.9;
        for format in [Format::Fcp7Xml, Format::Fcpxml] {
            assert_eq!(curve_count(&p, s, format), 1, "{format:?}: {interp:?}, X reaching further than Y");
        }
    }
}

/// A piece is shaped by the slope at either of its ends, unless it holds.
#[test]
fn a_slope_at_one_end_shapes_a_piece_that_does_not_hold() {
    for (eased, held, lost) in [(1, false, 1), (0, false, 1), (1, true, 0)] {
        let mut p = Project::new("Ends");
        let a = media(&mut p, "/m/a.mov", true, true, RATE);
        let s = sequence(&mut p, "Cut", RATE, false);
        let c = clip(&mut p, s, TrackKind::Video, 0, a, 0..48, 0);
        let (_, it) = p.sequence_mut(s).unwrap().find_item_mut(c).unwrap();
        let scale = it.effect_mut("motion").unwrap().param_mut("scale").unwrap();
        for (frame, value) in [(0, 1.0), (24, 5.0)] {
            scale.put_keyframe(RATE.tick_of(frame), ParamValue::Float(value));
        }
        if held {
            scale.keyframes[0].interp = Interpolation::Hold;
        }
        scale.set_interpolation(eased, Interpolation::Bezier);
        for format in [Format::Fcp7Xml, Format::Fcpxml] {
            assert_eq!(curve_count(&p, s, format), lost, "{format:?}: key {eased} eased, held {held}");
        }
    }
}

/// A slope that shapes no piece of the curve loses nothing: a lone keyframe, or pieces that hold.
#[test]
fn a_curve_without_a_shaped_piece_is_not_counted() {
    let mut p = Project::new("Flat");
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let (s, c) = curved_sequence(&mut p, "Cut", a);
    let scale = |p: &mut Project, change: &dyn Fn(&mut Param)| {
        let (_, it) = p.sequence_mut(s).unwrap().find_item_mut(c).unwrap();
        change(it.effect_mut("motion").unwrap().param_mut("scale").unwrap());
    };
    scale(&mut p, &|param| {
        for k in &mut param.keyframes {
            k.interp = Interpolation::Hold;
        }
    });
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(curve_count(&p, s, format), 0, "{format:?}: every piece holds");
    }
    scale(&mut p, &|param| {
        param.keyframes.retain(|k| k.out_slope.is_some());
        param.keyframes[0].interp = Interpolation::Bezier;
    });
    for format in [Format::Fcp7Xml, Format::Fcpxml] {
        assert_eq!(curve_count(&p, s, format), 0, "{format:?}: one keyframe");
    }
}

/// The live Ducking is an effect of a track, a submix or the Mix: OTIO alone has a place for it, on a track or the Mix.
#[test]
fn an_export_says_that_a_live_ducking_is_left_out() {
    let (mut p, inner) = project_with_a_title();
    let music = media(&mut p, "/m/music.wav", false, true, RATE);
    clip(&mut p, inner, TrackKind::Audio, 0, music, 0..48, 0);
    let about_ducking = |report: &Report| report.warnings().filter(|e| e.message.contains("Ducking")).map(|e| e.count).collect::<Vec<_>>();
    let all = [Format::Fcp7Xml, Format::Fcpxml, Format::Edl, Format::Aaf, Format::Omf];
    let mut duck = find_effect("ducking").unwrap().instance();
    duck.enabled = false;
    let q = p.sequence_mut(inner).unwrap();
    q.audio_tracks[0].effects.push(duck.clone());
    for format in all {
        assert!(about_ducking(&export_report(&p, inner, format).1).is_empty(), "{format:?}: a Ducking that is off changes nothing");
    }
    let q = p.sequence_mut(inner).unwrap();
    q.audio_tracks[0].effects[0].enabled = true;
    duck.enabled = true;
    q.master_effects.push(duck);
    for format in all {
        let report = export_report(&p, inner, format).1;
        assert_eq!(about_ducking(&report), [2], "{format:?}: {report}");
    }
    let (_, report) = export_edl_per_track(&p, inner, &ExportOptions::default()).unwrap();
    assert_eq!(about_ducking(&report), [2], "once for all the lists: {report}");
    assert!(about_ducking(&export_report(&p, inner, Format::Otio).1).is_empty());
    // nested: written as a timeline of its own in XML and AAF
    let outer = sequence(&mut p, "Outer", RATE, false);
    clip(&mut p, outer, TrackKind::Video, 0, inner, 0..48, 0);
    for format in [Format::Fcp7Xml, Format::Fcpxml, Format::Aaf] {
        let report = export_report(&p, outer, format).1;
        assert_eq!(about_ducking(&report), [2], "{format:?}: {report}");
    }
    // OTIO has no submixes: the Ducking of one is left out, those of the track and the Mix are not
    let id = filmcraft_project::TrackId(p.alloc_id());
    let mut bus = filmcraft_project::Track::new(id, TrackKind::Audio, "Bus".into());
    bus.effects.push(find_effect("ducking").unwrap().instance());
    p.sequence_mut(inner).unwrap().submix_tracks.push(bus);
    for root in [inner, outer] {
        let report = export_report(&p, root, Format::Otio).1;
        assert_eq!(about_ducking(&report), [1], "{report}");
    }
}
