//! Graphic (title) clips and adjustment layers have no equivalent in the interchange formats. An
//! export used to lose them without a word (FCP7 XML, OTIO, EDL) or with a line that named
//! nothing (FCPXML, AAF): every such clip is now named in the export report.

use crate::support;

use filmcraft_interchange::{ExportOptions, Format, Report, export, export_edl_per_track, import};
use filmcraft_project::{ItemId, ItemKind, Label, ParamValue, Project, TrackKind, find_effect};
use filmcraft_time::FrameRate;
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
    use filmcraft_project::{Axis, Interpolation};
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
    use filmcraft_project::{Interpolation, Param};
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
