//! b09-interchange#1: with Edit Audio Between Frames an audio clip can be shorter than a frame. One whose
//! two edges round to the same frame was written to FCP7 XML and EDL as an item with no length, and the
//! FCP7 import then dropped it without a word. The writers now leave it out and name it in the report,
//! and the import names any clip item with no length that it skips.

use crate::support;

use filmcraft_interchange::{ExportOptions, Format, Report, export, import};
use filmcraft_project::{ItemId, Project, TrackKind};
use filmcraft_time::{FrameRate, Tick};
use support::*;

const RATE: FrameRate = FrameRate::FPS_24;
const SLIVER: &str = "Sliver";

/// V1: a picture clip (frames 0–200) linked to the sliver. A1: a clip (0–150), the sliver a twentieth
/// of a frame after frame 150 and a third of a frame long, and a clip (151–200).
fn project_with_a_sliver() -> (Project, ItemId) {
    let mut p = Project::new("Slivers");
    let s = sequence(&mut p, "Cut", RATE, false);
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let picture = clip(&mut p, s, TrackKind::Video, 0, a, 0..200, 0);
    clip(&mut p, s, TrackKind::Audio, 0, a, 0..150, 0);
    let sliver = clip(&mut p, s, TrackKind::Audio, 0, a, 150..151, 150);
    clip(&mut p, s, TrackKind::Audio, 0, a, 151..200, 151);
    link(&mut p, s, &[picture, sliver]);
    let frame = f(RATE, 1);
    let (_, it) = p.sequence_mut(s).unwrap().find_item_mut(sliver).unwrap();
    it.name = SLIVER.into();
    it.start = f(RATE, 150) + Tick(frame.0 / 20);
    it.duration = Tick(frame.0 / 3);
    (p, s)
}

fn names_the_sliver(report: &Report) -> bool {
    report.warnings().any(|e| e.message.contains(&format!("\"{SLIVER}\"")))
}

/// The number in the first `<name>…</name>` of `block`.
fn number(block: &str, name: &str) -> i64 {
    let open = format!("<{name}>");
    let at = block.find(&open).unwrap_or_else(|| panic!("no <{name}> in {block}")) + open.len();
    block[at..].split('<').next().unwrap().trim().parse().unwrap()
}

#[test]
fn fcp7_xml_leaves_out_a_clip_shorter_than_a_frame_and_names_it() {
    let (p, s) = project_with_a_sliver();
    let (bytes, report) = export(&p, s, Format::Fcp7Xml, &ExportOptions::default()).expect("export");
    let xml = String::from_utf8(bytes.clone()).unwrap();
    let items: Vec<&str> = xml.split("<clipitem ").skip(1).collect();
    for item in &items {
        assert!(number(item, "end") > number(item, "start"), "a clip item with no length:\n{xml}");
    }
    assert!(names_the_sliver(&report), "{report}");
    // the sliver's link partner points only at clip items that are in the file
    let ids: Vec<&str> = items.iter().filter_map(|b| b.strip_prefix("id=\"")?.split('"').next()).collect();
    for link in xml.split("<linkclipref>").skip(1) {
        let target = link.split('<').next().unwrap();
        assert!(ids.contains(&target), "link to {target}, not in the file:\n{xml}");
    }
    let (imp, _) = import(&bytes, Format::Fcp7Xml, None).expect("import");
    let seq = imp.project.sequence(only_seq(&imp)).unwrap();
    let audio_back: usize = seq.tracks(TrackKind::Audio).iter().map(|t| t.items.len()).sum();
    let audio_written = items.iter().filter(|b| b.contains("<sourcetrack>")).count();
    assert_eq!(audio_back, audio_written, "every audio clip item written comes back:\n{xml}");
}

#[test]
fn edl_leaves_out_a_clip_shorter_than_a_frame_and_names_it() {
    let (p, s) = project_with_a_sliver();
    let (bytes, report) = export(&p, s, Format::Edl, &ExportOptions::default()).expect("export");
    let edl = String::from_utf8(bytes).unwrap();
    let events = edl.lines().filter(|l| l.split_whitespace().next().is_some_and(|n| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit())));
    for line in events {
        let record: Vec<&str> = line.split_whitespace().rev().take(2).collect();
        assert_ne!(record[0], record[1], "an event with no length: {line}\n{edl}");
    }
    assert!(names_the_sliver(&report), "{report}");
}

#[test]
fn fcp7_xml_import_names_a_clip_item_with_no_length() {
    let mut p = Project::new("Plain");
    let s = sequence(&mut p, "Cut", RATE, false);
    let a = media(&mut p, "/m/a.mov", true, true, RATE);
    let c = clip(&mut p, s, TrackKind::Video, 0, a, 0..48, 0);
    p.sequence_mut(s).unwrap().find_item_mut(c).unwrap().1.name = SLIVER.into();
    let (bytes, _) = export(&p, s, Format::Fcp7Xml, &ExportOptions::default()).expect("export");
    let xml = String::from_utf8(bytes).unwrap();
    let at = xml.find("<clipitem ").expect("a clip item");
    let (head, tail) = xml.split_at(at);
    assert!(tail.contains("<end>48</end>"), "{xml}");
    let xml = format!("{head}{}", tail.replacen("<end>48</end>", "<end>0</end>", 1));
    let (imp, report) = import(xml.as_bytes(), Format::Fcp7Xml, None).expect("import");
    let seq = imp.project.sequence(only_seq(&imp)).unwrap();
    assert!(seq.tracks(TrackKind::Video).iter().all(|t| t.items.is_empty()), "{xml}");
    assert!(names_the_sliver(&report), "{report}");
}
