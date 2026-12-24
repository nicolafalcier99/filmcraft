use super::*;
use filmcraft_project::{AudioType, Caption, CaptionFormat, CaptionTrack, EssentialSound, Label, Project, SequenceSettings, TrackKind, TransitionAlign};
use filmcraft_time::FrameRate;
use proptest::prelude::*;

mod time_rule;

const R: FrameRate = FrameRate::FPS_24;

fn f(n: i64) -> Tick {
    R.tick_of(n)
}

struct Fx {
    seq: Sequence,
    next: u64,
}

fn media(_: ItemId) -> Option<Tick> {
    Some(f(1000))
}

impl Fx {
    fn new() -> Self {
        let mut p = Project::new("t");
        let s = p.new_sequence("s", SequenceSettings { frame_rate: R, ..Default::default() }, 3, 2, None);
        let seq = p.sequence(s).unwrap().clone();
        Self { seq, next: 10_000 }
    }
    fn ctx<'a>(next: &'a mut u64) -> EditCtx<'a> {
        EditCtx { next_id: next, media_duration: &media, media_start: &|_| Tick::ZERO, min_duration: f(1) }
    }
    fn v(&self, i: usize) -> TrackId {
        self.seq.video_tracks[i].id
    }
    fn a(&self, i: usize) -> TrackId {
        self.seq.audio_tracks[i].id
    }
    fn item(&mut self, start: i64, dur: i64, src_in: i64) -> TrackItem {
        self.next += 1;
        TrackItem {
            custom_label_color: None,
            id: ClipId(self.next),
            item: ItemId(1),
            name: format!("c{}", self.next),
            label: Label::Iris,
            start: f(start),
            duration: f(dur),
            source_in: f(src_in),
            speed: 1.0,
            reverse: false,
            enabled: true,
            link: None,
            group: None,
            effects: vec![],
            markers: vec![],
            gain_db: 0.0,
            frame_hold: None,
            scale_to_frame: false,
            essential: None,
            multicam: None,
            time_interpolation: Default::default(),
            maintain_pitch: false,
            hold_filters: false,
            field_options: None,
            source_channels: Vec::new(),
            audio_stream: 0,
            graphic: None,
        }
    }
    fn put(&mut self, track: TrackId, start: i64, dur: i64, src_in: i64) -> ClipId {
        let it = self.item(start, dur, src_in);
        let id = it.id;
        let mut n = self.next;
        overwrite(&mut self.seq, vec![(track, it)], &mut Self::ctx(&mut n)).unwrap();
        self.next = n;
        id
    }
    fn spans(&self, track: TrackId) -> Vec<(i64, i64)> {
        self.seq.track(track).unwrap().items.iter().map(|i| (R.frame_at(i.start), R.frame_at(i.duration))).collect()
    }
    /// Adds audio tracks below the others until there are `count`.
    fn add_audio_tracks(&mut self, count: usize) {
        while self.seq.audio_tracks.len() < count {
            let id = TrackId(self.next);
            self.next += 1;
            self.seq.audio_tracks.push(Track::new(id, TrackKind::Audio, format!("A{}", self.seq.audio_tracks.len() + 1)));
        }
    }
    fn add_caption_track(&mut self, name: &str, format: CaptionFormat) -> TrackId {
        let tid = TrackId(self.next);
        self.next += 1;
        let ct = CaptionTrack::new(tid, name.into(), format);
        self.seq.caption_tracks.push(ct);
        tid
    }
    fn add_caption(&mut self, track: TrackId, start: i64, dur: i64, text: &str) -> ClipId {
        let mut n = self.next;
        let id = captions::add_caption(&mut self.seq, track, f(start), f(dur), text, &mut Self::ctx(&mut n)).unwrap();
        self.next = n;
        id
    }
    fn caption_spans(&self, track: TrackId) -> Vec<(i64, i64, String)> {
        self.seq.caption_track(track).unwrap().captions.iter().map(|c| (R.frame_at(c.start), R.frame_at(c.duration), c.text.clone())).collect()
    }
}

#[test]
fn move_rejects_repeated_clip_ids_without_mutation() {
    for insert_mode in [false, true] {
        let mut fx = Fx::new();
        let (v1, v2) = (fx.v(0), fx.v(1));
        let c = fx.put(v1, 0, 10, 0);
        let before = fx.seq.clone();
        let mut n = fx.next;
        let result = move_items(&mut fx.seq, &[(c, v1, f(20)), (c, v2, f(20))], insert_mode, &mut Fx::ctx(&mut n));
        assert!(result.is_err(), "moving one identity to two tracks must be rejected: {result:?}");
        assert_eq!(fx.seq, before);
        assert_eq!(n, fx.next, "a rejected move consumes no ids");
    }
}

#[test]
fn overwrite_splits_underlying() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    fx.put(v1, 0, 100, 0);
    fx.put(v1, 40, 20, 500);
    assert_eq!(fx.spans(v1), vec![(0, 40), (40, 20), (60, 40)]);
    let right = &fx.seq.track(v1).unwrap().items[2];
    assert_eq!(right.source_in, f(60), "right remainder keeps media continuity");
    fx.seq.check().unwrap();
}

#[test]
fn insert_ripples_sync_locked_tracks() {
    let mut fx = Fx::new();
    let (v1, v2, a1) = (fx.v(0), fx.v(1), fx.a(0));
    fx.put(v1, 0, 50, 0);
    fx.put(v2, 60, 10, 0);
    fx.put(a1, 0, 100, 0);
    fx.seq.track_mut(v2).unwrap().sync_lock = false;
    let it = fx.item(20, 10, 0);
    let mut n = fx.next;
    insert(&mut fx.seq, vec![(v1, it)], &mut Fx::ctx(&mut n)).unwrap();
    fx.next = n;
    assert_eq!(fx.spans(v1), vec![(0, 20), (20, 10), (30, 30)]);
    assert_eq!(fx.spans(a1), vec![(0, 20), (30, 80)], "sync-locked audio split and shifted");
    assert_eq!(fx.spans(v2), vec![(60, 10)], "not sync-locked: untouched");
}

#[test]
fn insert_of_a_between_frames_audio_clip_moves_video_by_whole_frames() {
    let mut fx = Fx::new();
    let (v1, a1, a2) = (fx.v(0), fx.a(0), fx.a(1));
    let v = fx.put(v1, 150, 20, 0);
    let a = fx.put(a2, 150, 20, 0);
    let mut it = fx.item(100, 30, 0);
    it.duration += Tick(f(1).0 / 3);
    let len = it.duration;
    let mut n = fx.next;
    insert(&mut fx.seq, vec![(a1, it)], &mut Fx::ctx(&mut n)).unwrap();
    fx.next = n;
    let clip = fx.seq.find_item(v).unwrap().1;
    assert_eq!(R.snap(clip.start), clip.start, "video starts on a frame");
    assert_eq!(R.snap(clip.end()), clip.end(), "video ends on a frame");
    let shift = clip.start - f(150);
    assert!(shift >= len && shift - len < f(1), "the gap is the audio rounded up to a frame: {shift:?} for {len:?}");
    assert_eq!(fx.seq.find_item(a).unwrap().1.start - f(150), shift, "later audio moves with the video");
}

#[test]
fn razor_keeps_content_continuous() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let c = fx.put(v1, 10, 100, 200);
    let before = fx.seq.find_item(c).unwrap().1.source_time_at(f(70));
    let mut n = fx.next;
    let new = razor(&mut fx.seq, &[], f(50), &mut Fx::ctx(&mut n));
    assert_eq!(new.len(), 1);
    let right = fx.seq.find_item(new[0]).unwrap().1;
    assert_eq!(right.source_time_at(f(70)), before);
    assert_eq!(fx.spans(v1), vec![(10, 40), (50, 60)]);
}

#[test]
fn extract_and_lift() {
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    fx.put(v1, 0, 100, 0);
    fx.put(a1, 0, 100, 0);
    let mut n = fx.next;
    lift(&mut fx.seq, &[v1], TimeRange::new(f(10), f(10)), &mut Fx::ctx(&mut n));
    assert_eq!(fx.spans(v1), vec![(0, 10), (20, 80)]);
    extract(&mut fx.seq, &[v1], TimeRange::new(f(30), f(10)), &mut Fx::ctx(&mut n));
    assert_eq!(fx.spans(v1), vec![(0, 10), (20, 10), (30, 60)]);
    assert_eq!(fx.spans(a1), vec![(0, 30), (30, 60)]);
}

#[test]
fn ripple_delete_and_conflict() {
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let a = fx.put(v1, 0, 10, 0);
    fx.put(v1, 10, 10, 0);
    ripple_delete_items(&mut fx.seq, &[a]).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 10)]);
    // a clip that would land on another one blocks the ripple
    let b = fx.put(v1, 20, 10, 0);
    fx.put(a1, 5, 10, 0);
    fx.put(a1, 22, 3, 0);
    let refused = ripple_delete_items(&mut fx.seq, &[b]).unwrap_err();
    assert!(matches!(&refused, EditError::RippleBlocked(clips) if clips.contains("A1")), "names the track in the way: {refused}");
    assert_eq!(fx.spans(v1), vec![(0, 10), (20, 10)], "unchanged on failure");
}

/// A music bed across a gap used to refuse Ripple Delete, for the gap and for the clip alike: it stays put now, and
/// what starts in or after the gap moves on every sync-locked track.
#[test]
fn a_ripple_delete_leaves_a_clip_that_starts_before_the_gap_and_moves_the_rest_together() {
    for of_a_gap in [true, false] {
        let mut fx = Fx::new();
        let (v1, v2, a1, a2) = (fx.v(0), fx.v(1), fx.a(0), fx.a(1));
        fx.put(v1, 0, 20, 0);
        let gone = (!of_a_gap).then(|| fx.put(v1, 20, 10, 0));
        fx.put(v1, 30, 10, 0);
        fx.put(v2, 35, 5, 0);
        fx.put(a1, 0, 100, 0);
        fx.put(a2, 22, 3, 0);
        fx.put(a2, 50, 5, 0);
        match gone {
            Some(clip) => assert_eq!(ripple_delete_items(&mut fx.seq, &[clip]).unwrap(), vec![TimeRange::new(f(20), f(10))]),
            None => {
                assert_eq!(closable_gap(&fx.seq, v1, f(25)), Ok(TimeRange::new(f(20), f(10))), "the menu offers it");
                close_gap(&mut fx.seq, v1, f(25)).unwrap();
            }
        }
        assert_eq!(fx.spans(v1), vec![(0, 20), (20, 10)]);
        assert_eq!(fx.spans(v2), vec![(25, 5)]);
        assert_eq!(fx.spans(a1), vec![(0, 100)], "the music bed stays");
        assert_eq!(fx.spans(a2), vec![(12, 3), (40, 5)], "a sound that starts in the gap moves with what follows");
    }
}

#[test]
fn a_ripple_delete_keeps_linked_picture_and_sound_together() {
    let mut fx = Fx::new();
    let (v1, a1, a2) = (fx.v(0), fx.a(0), fx.a(1));
    let link = |fx: &mut Fx, clips: &[ClipId], link: u64| {
        for t in fx.seq.all_tracks_mut() {
            t.items.iter_mut().filter(|i| clips.contains(&i.id)).for_each(|i| i.link = Some(link));
        }
    };
    let before = fx.put(v1, 0, 20, 0);
    let after = fx.put(v1, 40, 20, 0);
    // the sound of the picture before the gap runs on into it (an L cut); the sound of the one after it starts before
    // the gap (a J cut)
    let tail = fx.put(a1, 0, 30, 0);
    let lead = fx.put(a2, 35, 25, 0);
    link(&mut fx, &[before, tail], 1);
    link(&mut fx, &[after, lead], 2);
    close_gap(&mut fx.seq, v1, f(30)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 20), (20, 20)]);
    assert_eq!(fx.spans(a1), vec![(0, 30)]);
    assert_eq!(fx.spans(a2), vec![(15, 25)]);

    // also where the sound starts before the gap itself, or the picture's own tail starts inside it
    let mut fx = Fx::new();
    let (v1, a1, a2) = (fx.v(0), fx.a(0), fx.a(1));
    let before = fx.put(v1, 0, 20, 0);
    let after = fx.put(v1, 40, 20, 0);
    let late = fx.put(a1, 22, 3, 0);
    let early = fx.put(a2, 18, 40, 0);
    link(&mut fx, &[before, late], 1);
    link(&mut fx, &[after, early], 2);
    // (a sound moved past the start of the sequence would refuse)
    close_gap(&mut fx.seq, v1, f(30)).unwrap_err();
    assert_eq!(fx.spans(v1), vec![(0, 20), (40, 20)]);
    let mut fx2 = Fx { seq: fx.seq.clone(), next: fx.next };
    for t in fx2.seq.all_tracks_mut() {
        t.items.iter_mut().for_each(|i| i.start += f(10));
    }
    close_gap(&mut fx2.seq, v1, f(40)).unwrap();
    assert_eq!(fx2.spans(v1), vec![(10, 20), (30, 20)]);
    assert_eq!(fx2.spans(a1), vec![(32, 3)], "stays with the picture before the gap");
    assert_eq!(fx2.spans(a2), vec![(8, 40)], "moves with the picture after it");
}

#[test]
fn a_refused_ripple_delete_names_every_clip_in_the_way() {
    let mut fx = Fx::new();
    let (v1, a1, a2) = (fx.v(0), fx.a(0), fx.a(1));
    fx.put(v1, 0, 20, 0);
    fx.put(v1, 40, 20, 0);
    for track in [a1, a2] {
        fx.put(track, 0, 30, 0);
        fx.put(track, 30, 30, 0);
    }
    let names: Vec<String> = [a1, a2].iter().map(|t| fx.seq.track(*t).unwrap().items[1].name.clone()).collect();
    let before = fx.seq.clone();
    let shown = closable_gap(&fx.seq, v1, f(30)).unwrap_err();
    assert_eq!(close_gap(&mut fx.seq, v1, f(30)), Err(shown.clone()), "the greyed-out menu gives the same reason");
    assert_eq!(fx.seq, before);
    let shown = shown.to_string();
    for part in ["A1", "A2", &names[0], &names[1]] {
        assert!(shown.contains(part), "{part} in: {shown}");
    }
    // a track that is locked, or not sync-locked, stays as it is and is in nobody's way
    for track in fx.seq.audio_tracks.iter_mut() {
        if track.id == a1 { track.locked = true } else { track.sync_lock = false }
    }
    close_gap(&mut fx.seq, v1, f(30)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 20), (20, 20)]);
    assert_eq!((fx.spans(a1), fx.spans(a2)), (vec![(0, 30), (30, 30)], vec![(0, 30), (30, 30)]));
}

#[test]
fn a_ripple_delete_takes_a_moved_clips_fades_along() {
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    fx.put(v1, 0, 20, 0);
    fx.put(v1, 40, 20, 0);
    let bed = fx.put(a1, 0, 25, 0);
    let sound = fx.put(a1, 45, 10, 0);
    let fade = |id, from, to, start: i64| Transition {
        id: TransitionId(id),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(start),
        duration: f(4),
        from,
        to,
        align: Default::default(),
        reverse: false,
    };
    let track = fx.seq.track_mut(a1).unwrap();
    track.transitions = vec![fade(1, Some(bed), None, 21), fade(2, None, Some(sound), 45), fade(3, Some(sound), None, 51)];
    close_gap(&mut fx.seq, v1, f(30)).unwrap();
    let starts: Vec<Tick> = fx.seq.track(a1).unwrap().transitions.iter().map(|t| t.start).collect();
    assert_eq!(fx.spans(a1), vec![(0, 25), (25, 10)]);
    assert_eq!(starts, vec![f(21), f(25), f(31)], "the bed's fade out stays, the sound's fades move");
}

#[test]
fn ripple_delete_closes_the_time_free_on_every_track() {
    // four clips on V1 with their sounds on A1; the second sound starts 2 early and ends 2 late
    let build = || {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        let v: Vec<ClipId> = [(0, 10), (10, 10), (20, 10), (30, 10)].iter().map(|(s, d)| fx.put(v1, *s, *d, 0)).collect();
        let a: Vec<ClipId> = [(0, 8), (8, 14), (22, 8), (30, 10)].iter().map(|(s, d)| fx.put(a1, *s, *d, 0)).collect();
        (fx, v, a)
    };
    let span = |start, len| TimeRange::new(f(start), f(len));
    // one clip with a split edit on both sides: the picture's stretch closes, everything later stays in sync
    let (mut fx, v, a) = build();
    assert_eq!(ripple_delete_items(&mut fx.seq, &[v[1], a[1]]), Ok(vec![span(10, 10)]));
    assert_eq!(fx.spans(fx.v(0)), vec![(0, 10), (10, 10), (20, 10)]);
    assert_eq!(fx.spans(fx.a(0)), vec![(0, 8), (12, 8), (20, 10)]);
    fx.seq.check().unwrap();
    // two neighbours with a split edit between them close as one stretch
    let (mut fx, v, a) = build();
    assert_eq!(ripple_delete_items(&mut fx.seq, &[v[1], a[1], v[2], a[2]]), Ok(vec![span(10, 20)]));
    assert_eq!(fx.spans(fx.v(0)), vec![(0, 10), (10, 10)]);
    assert_eq!(fx.spans(fx.a(0)), vec![(0, 8), (10, 10)]);
    // clips apart in time each close their own gap
    let (mut fx, v, a) = build();
    assert_eq!(ripple_delete_items(&mut fx.seq, &[v[0], a[0], v[3], a[3]]), Ok(vec![span(0, 8), span(30, 10)]));
    fx.seq.check().unwrap();

    // straight cuts with the sounds on alternating tracks: V1 [0,10) [10,20) [20,30), A1 [0,10) [20,30), A2 [10,20)
    let mut fx = Fx::new();
    let (v1, a1, a2) = (fx.v(0), fx.a(0), fx.a(1));
    let v: Vec<ClipId> = [0, 10, 20].iter().map(|s| fx.put(v1, *s, 10, 0)).collect();
    let (s0, s1) = (fx.put(a1, 0, 10, 0), fx.put(a2, 10, 10, 0));
    fx.put(a1, 20, 10, 0);
    assert_eq!(ripple_delete_items(&mut fx.seq, &[v[0], s0, v[1], s1]), Ok(vec![span(0, 20)]));
    assert_eq!((fx.spans(v1), fx.spans(a1), fx.spans(a2)), (vec![(0, 10)], vec![(0, 10)], vec![]));

    // a sound shorter than its picture with nothing round it: the whole picture closes
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let (p, s) = (fx.put(v1, 10, 10, 0), fx.put(a1, 12, 6, 0));
    fx.put(v1, 20, 10, 0);
    fx.put(a1, 20, 10, 0);
    assert_eq!(ripple_delete_items(&mut fx.seq, &[p, s]), Ok(vec![span(10, 10)]));
    // with the neighbours' sound right up against it, only the sound's stretch can close
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    fx.put(a1, 0, 12, 0);
    let (p, s) = (fx.put(v1, 10, 10, 0), fx.put(a1, 12, 6, 0));
    fx.put(v1, 20, 10, 0);
    fx.put(a1, 18, 12, 0);
    assert_eq!(ripple_delete_items(&mut fx.seq, &[p, s]), Ok(vec![span(12, 6)]));
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(14, 10)], vec![(0, 12), (12, 12)]));

    // a linked sound on a locked track stays, and does not shrink the gap that closes
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let (p, s) = (fx.put(v1, 10, 10, 0), fx.put(a1, 12, 6, 0));
    fx.put(v1, 20, 10, 0);
    fx.seq.track_mut(a1).unwrap().locked = true;
    fx.seq.track_mut(a1).unwrap().sync_lock = false;
    assert_eq!(ripple_delete_items(&mut fx.seq, &[p, s]), Ok(vec![span(10, 10)]));
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(10, 10)], vec![(12, 6)]));

    // nothing can close: what stays on each track covers the other track's deleted time. Refused, unchanged.
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let x = fx.put(v1, 10, 10, 0);
    fx.put(v1, 30, 10, 0);
    fx.put(a1, 10, 10, 0);
    let y = fx.put(a1, 30, 10, 0);
    let before = fx.seq.clone();
    assert!(matches!(ripple_delete_items(&mut fx.seq, &[x, y]), Err(EditError::Other(_))));
    assert_eq!(fx.seq, before);
}

#[test]
fn ripple_delete_sync_locked_caption_tracks() {
    // 1. Basic ripple delete with before, inside, overlapping, and after captions.
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a1 = fx.a(0);
    let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);

    let _v0 = fx.put(v1, 0, 10, 0);
    let v1_clip = fx.put(v1, 10, 10, 0);
    let _v2 = fx.put(v1, 20, 10, 0);
    let _a0 = fx.put(a1, 0, 10, 0);
    let a1_clip = fx.put(a1, 10, 10, 0);
    let _a2 = fx.put(a1, 20, 10, 0);

    fx.add_caption(c1, 2, 6, "before");
    fx.add_caption(c1, 12, 4, "inside");
    fx.add_caption(c1, 18, 6, "overlap");
    fx.add_caption(c1, 26, 4, "after");

    ripple_delete_items(&mut fx.seq, &[v1_clip, a1_clip]).unwrap();

    assert_eq!(
        fx.caption_spans(c1),
        vec![(2, 6, "before".into()), (10, 4, "overlap".into()), (16, 4, "after".into()),],
        "captions follow ripple delete on sync-locked track"
    );

    // 2. Locked caption track and sync_lock=false caption track remain untouched.
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let c_locked = fx.add_caption_track("C_Locked", CaptionFormat::Subtitle);
    let c_unsynced = fx.add_caption_track("C_Unsynced", CaptionFormat::Subtitle);
    fx.seq.caption_track_mut(c_locked).unwrap().locked = true;
    fx.seq.caption_track_mut(c_unsynced).unwrap().sync_lock = false;

    fx.seq.caption_track_mut(c_locked).unwrap().captions.push(Caption {
        id: ClipId(50001),
        start: f(15),
        duration: f(10),
        text: "locked".into(),
        speaker: None,
        cue_id: None,
        settings: String::new(),
    });
    fx.seq.caption_track_mut(c_unsynced).unwrap().captions.push(Caption {
        id: ClipId(50002),
        start: f(15),
        duration: f(10),
        text: "unsynced".into(),
        speaker: None,
        cue_id: None,
        settings: String::new(),
    });

    let _v0 = fx.put(v1, 0, 10, 0);
    let v1_clip = fx.put(v1, 10, 10, 0);
    let _v2 = fx.put(v1, 20, 10, 0);
    ripple_delete_items(&mut fx.seq, &[v1_clip]).unwrap();

    assert_eq!(fx.caption_spans(c_locked), vec![(15, 10, "locked".into())]);
    assert_eq!(fx.caption_spans(c_unsynced), vec![(15, 10, "unsynced".into())]);

    // 3. Multiple separated spans: right-to-left ripple updates captions correctly for each span.
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
    let _v0 = fx.put(v1, 0, 10, 0);
    let v1_clip = fx.put(v1, 10, 10, 0);
    let _v2 = fx.put(v1, 20, 10, 0);
    let v3_clip = fx.put(v1, 30, 10, 0);
    let _v4 = fx.put(v1, 40, 10, 0);

    fx.add_caption(c1, 5, 3, "c0");
    fx.add_caption(c1, 12, 4, "c1_inside");
    fx.add_caption(c1, 22, 6, "c2_between");
    fx.add_caption(c1, 32, 4, "c3_inside");
    fx.add_caption(c1, 42, 6, "c4_after");

    ripple_delete_items(&mut fx.seq, &[v1_clip, v3_clip]).unwrap();
    assert_eq!(fx.caption_spans(c1), vec![(5, 3, "c0".into()), (12, 6, "c2_between".into()), (22, 6, "c4_after".into()),]);

    // 4. A later span can already ripple captions before an earlier media conflict aborts.
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
    let _v0 = fx.put(v1, 0, 10, 0);
    let v1_clip = fx.put(v1, 10, 10, 0);
    let _v2 = fx.put(v1, 20, 10, 0);
    let v3_clip = fx.put(v1, 30, 10, 0);
    let _v4 = fx.put(v1, 40, 10, 0);
    fx.put(a1, 0, 5, 0);
    fx.put(a1, 12, 5, 0);
    fx.add_caption(c1, 2, 4, "cap_before");
    fx.add_caption(c1, 12, 4, "cap_inside");
    fx.add_caption(c1, 42, 4, "cap_after");

    let before = fx.seq.clone();
    assert!(matches!(ripple_delete_items(&mut fx.seq, &[v1_clip, v3_clip]), Err(EditError::RippleBlocked(_))));
    assert_eq!(fx.seq, before, "conflict restores the complete sequence after a later span was processed");
}

#[test]
fn close_gap_works() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    fx.put(v1, 0, 10, 0);
    fx.put(v1, 25, 10, 0);
    close_gap(&mut fx.seq, v1, f(15)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 10), (10, 10)]);
}

/// Closing a gap takes the captions of unlocked, sync-locked caption tracks along, by the rule of a ripple delete of
/// clips: what follows moves, a caption inside the gap goes, one across an edge of it is cut back.
#[test]
fn closing_a_gap_moves_sync_locked_captions_by_the_ripple_delete_rule() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    fx.put(v1, 0, 20, 0);
    fx.put(v1, 40, 40, 0);
    let synced = [fx.add_caption_track("C1", CaptionFormat::Subtitle), fx.add_caption_track("C2", CaptionFormat::Subtitle)];
    let locked = fx.add_caption_track("C3", CaptionFormat::Subtitle);
    let unsynced = fx.add_caption_track("C4", CaptionFormat::Subtitle);
    for c in synced.into_iter().chain([locked, unsynced]) {
        fx.add_caption(c, 15, 10, "into");
        fx.add_caption(c, 28, 4, "inside");
        fx.add_caption(c, 36, 8, "out of");
        fx.add_caption(c, 50, 10, "after");
    }
    fx.seq.caption_track_mut(locked).unwrap().locked = true;
    fx.seq.caption_track_mut(unsynced).unwrap().sync_lock = false;
    let (before_locked, before_unsynced) = (fx.caption_spans(locked), fx.caption_spans(unsynced));
    close_gap(&mut fx.seq, v1, f(30)).unwrap();
    for c in synced {
        assert_eq!(fx.caption_spans(c), vec![(15, 5, "into".into()), (20, 4, "out of".into()), (30, 10, "after".into())]);
    }
    assert_eq!(fx.caption_spans(locked), before_locked);
    assert_eq!(fx.caption_spans(unsynced), before_unsynced);
}

/// A picture gap at 20..40 with the sounds `sounds` (audio track, start, duration, linked to the picture after the gap)
/// and the captions `captions`, closed by [`close_gap`] and by [`ripple_delete_items`] of a clip that fills it. Gives
/// where the captions are then, which is the same.
fn captions_after_a_picture_gap(sounds: &[(usize, i64, i64, bool)], captions: &[(i64, i64, &str)], set: impl Fn(&mut Fx)) -> Vec<(i64, i64, String)> {
    let results = [false, true].map(|delete_the_clip| {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        fx.put(v1, 0, 20, 0);
        let filler = fx.put(v1, 20, 20, 0);
        let after = fx.put(v1, 40, 80, 0);
        for &(track, start, dur, linked) in sounds {
            fx.add_audio_tracks(track + 1);
            let track = fx.a(track);
            let sound = fx.put(track, start, dur, 0);
            if linked {
                for id in [after, sound] {
                    fx.seq.find_item_mut(id).unwrap().1.link = Some(77);
                }
            }
        }
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        for &(start, dur, text) in captions {
            fx.add_caption(c1, start, dur, text);
        }
        set(&mut fx);
        if delete_the_clip {
            ripple_delete_items(&mut fx.seq, &[filler]).unwrap();
        } else {
            delete_items(&mut fx.seq, &[filler]);
            close_gap(&mut fx.seq, v1, f(30)).unwrap();
        }
        assert_eq!(fx.spans(v1), vec![(0, 20), (20, 80)], "the picture closed");
        fx.seq.check().unwrap();
        fx.caption_spans(c1)
    });
    assert_eq!(results[0], results[1], "closing the gap and ripple deleting a clip in it follow one rule");
    results[0].clone()
}

fn caps(captions: &[(i64, i64, &str)]) -> Vec<(i64, i64, String)> {
    captions.iter().map(|&(start, dur, text)| (start, dur, text.to_string())).collect()
}

/// Types the sounds on audio track `track` in Essential Sound.
fn typed(fx: &mut Fx, track: usize, kind: AudioType) {
    let id = fx.a(track);
    for item in &mut fx.seq.track_mut(id).unwrap().items {
        item.essential = Some(EssentialSound::new(kind));
    }
}

/// The gap is in the picture only: no sound moves, and there is some after it. So the captions stay where they are,
/// whole.
#[test]
fn captions_stay_when_only_the_picture_closes() {
    let words = [(15, 10, "into"), (26, 8, "inside"), (36, 8, "out of"), (50, 10, "after"), (100, 40, "past the sound")];
    assert_eq!(captions_after_a_picture_gap(&[(0, 0, 120, false)], &words, |_| ()), caps(&words));
    // sounds that would follow the picture, held in place by a lock or with Sync Lock off
    for locked in [true, false] {
        let sounds = [(0, 0, 22, false), (0, 24, 12, false), (0, 36, 40, false)];
        let got = captions_after_a_picture_gap(&sounds, &words, |fx| {
            let a1 = fx.a(0);
            let track = fx.seq.track_mut(a1).unwrap();
            (track.locked, track.sync_lock) = (locked, false);
        });
        assert_eq!(got, caps(&words), "locked: {locked}");
        // music that moves does not count
        let got = captions_after_a_picture_gap(&[(0, 0, 120, false), (1, 42, 40, false)], &words, |fx| typed(fx, 1, AudioType::Music));
        assert_eq!(got, caps(&words));
    }
}

/// With no sound after the gap, or music only, there is nothing the captions belong to: they go by time.
#[test]
fn captions_go_by_time_without_sound_after_the_gap() {
    let words = [(5, 10, "before"), (15, 10, "into"), (26, 8, "inside"), (50, 10, "after")];
    let by_time = caps(&[(5, 10, "before"), (15, 5, "into"), (30, 10, "after")]);
    assert_eq!(captions_after_a_picture_gap(&[], &words, |_| ()), by_time);
    assert_eq!(captions_after_a_picture_gap(&[(0, 0, 30, false)], &words, |_| ()), by_time, "the sound ends in the gap");
    for kind in [AudioType::Music, AudioType::Sfx, AudioType::Ambience] {
        assert_eq!(captions_after_a_picture_gap(&[(0, 0, 120, false)], &words, |fx| typed(fx, 0, kind)), by_time, "{kind:?}");
    }
}

/// The talk is cut in pieces with the picture and moves. Then every caption goes by time, whatever other sound runs
/// through and wherever the caption is: on the talk, in a pause, or much longer than its word.
#[test]
fn captions_go_by_time_when_talk_moves() {
    let words = [(5, 10, "first"), (26, 8, "lifted"), (44, 10, "second"), (58, 6, "pause"), (70, 30, "long read")];
    let by_time = caps(&[(5, 10, "first"), (24, 10, "second"), (38, 6, "pause"), (50, 30, "long read")]);
    let talk = |track: usize| [(track, 2, 15, false), (track, 42, 14, false), (track, 66, 6, false)];
    for music in 0..=2 {
        let mut sounds: Vec<_> = (0..music).map(|track| (track, 0, 120, false)).collect();
        sounds.extend(talk(music));
        assert_eq!(captions_after_a_picture_gap(&sounds, &words, |_| ()), by_time, "{music} tracks above that stay");
        for one in &words[2..] {
            let moved = [(one.0 - 20, one.1, one.2)];
            assert_eq!(captions_after_a_picture_gap(&sounds, &[*one], |_| ()), caps(&moved), "alone, {music} tracks above");
        }
        // muted or switched off for a moment
        for muted in 0..=music {
            let got = captions_after_a_picture_gap(&sounds, &words, |fx| {
                let track = fx.a(muted);
                fx.seq.track_mut(track).unwrap().muted = true;
            });
            assert_eq!(got, by_time, "A{} muted, {music} tracks above", muted + 1);
        }
        let got = captions_after_a_picture_gap(&sounds, &words, |fx| {
            let track = fx.a(music);
            fx.seq.track_mut(track).unwrap().items.iter_mut().for_each(|i| i.enabled = false);
        });
        assert_eq!(got, by_time);
        let got = captions_after_a_picture_gap(&sounds, &words, |fx| (0..music).for_each(|track| typed(fx, track, AudioType::Music)));
        assert_eq!(got, by_time);
    }
    // a narration that stays, and noise linked to the picture after the gap
    let narration = [(0, 0, 120, false), (1, 40, 50, true)];
    assert_eq!(captions_after_a_picture_gap(&narration, &words, |_| ()), by_time);
}

/// A caption on sound typed Dialogue does what that does, whole: it stays with a narration that stays while music or
/// noise moves, and goes with talk that starts before its picture. The other captions go by time.
#[test]
fn captions_on_dialogue_do_what_it_does() {
    let words = [(5, 10, "first"), (26, 8, "inside"), (44, 10, "second"), (70, 10, "third")];
    let by_time = caps(&[(5, 10, "first"), (24, 10, "second"), (50, 10, "third")]);
    for (narration, other) in [(0, 1), (1, 0)] {
        let sounds = [(narration, 0, 120, false), (other, 42, 60, false)];
        assert_eq!(captions_after_a_picture_gap(&sounds, &words, |_| ()), by_time, "nothing is typed");
        let named = captions_after_a_picture_gap(&sounds, &words, |fx| typed(fx, narration, AudioType::Dialogue));
        assert_eq!(named, caps(&words), "narration on A{}", narration + 1);
        // two that disagree
        let both = captions_after_a_picture_gap(&sounds, &words, |fx| (0..2).for_each(|track| typed(fx, track, AudioType::Dialogue)));
        assert_eq!(both, by_time);
    }
    let words = [(2, 6, "before"), (30, 8, "early"), (38, 10, "across"), (60, 10, "after")];
    let early = [(0, 30, 60, true)];
    assert_eq!(captions_after_a_picture_gap(&early, &words, |_| ()), caps(&[(2, 6, "before"), (20, 8, "across"), (40, 10, "after")]));
    let got = captions_after_a_picture_gap(&early, &words, |fx| typed(fx, 0, AudioType::Dialogue));
    assert_eq!(got, caps(&[(2, 6, "before"), (10, 8, "early"), (18, 10, "across"), (40, 10, "after")]));
}

/// A narration typed Dialogue over the end of one clip and the gap, and an interview linked to the picture after it: the
/// caption of the narration stays and those of the interview go by time. Where they would land on each other or change
/// places, all of them go by time; none is made shorter to fit.
#[test]
fn captions_that_would_collide_all_go_by_time() {
    let sounds = [(0, 10, 28, false), (1, 40, 80, true)];
    let at = |words: &[(i64, i64, &str)]| captions_after_a_picture_gap(&sounds, words, |fx| typed(fx, 0, AudioType::Dialogue));
    assert_eq!(at(&[(26, 10, "told"), (60, 8, "said")]), caps(&[(26, 10, "told"), (40, 8, "said")]));
    assert_eq!(at(&[(26, 10, "told"), (56, 8, "said")]), caps(&[(26, 10, "told"), (36, 8, "said")]), "one ends where the other starts");
    assert_eq!(at(&[(26, 10, "told"), (55, 8, "said")]), caps(&[(35, 8, "said")]), "on each other");
    assert_eq!(at(&[(28, 8, "told"), (42, 5, "said")]), caps(&[(22, 5, "said")]), "in another order");
    // a second caption track that would be clear on its own goes by time with the first
    let mut second = Vec::new();
    for said in [56, 55] {
        let mut fx = Fx::new();
        let (v1, a1, a2) = (fx.v(0), fx.a(0), fx.a(1));
        fx.put(v1, 0, 20, 0);
        fx.put(v1, 40, 80, 0);
        fx.put(a1, 10, 28, 0);
        fx.put(a2, 40, 80, 0);
        typed(&mut fx, 0, AudioType::Dialogue);
        let (c1, c2) = (fx.add_caption_track("C1", CaptionFormat::Subtitle), fx.add_caption_track("C2", CaptionFormat::Subtitle));
        fx.add_caption(c1, 26, 10, "told");
        fx.add_caption(c1, said, 8, "said");
        fx.add_caption(c2, 26, 10, "detto");
        close_gap(&mut fx.seq, v1, f(30)).unwrap();
        second.push(fx.caption_spans(c2));
    }
    assert_eq!(second, [caps(&[(26, 10, "detto")]), caps(&[])]);
}

/// Every closed stretch of one action decides for itself.
#[test]
fn several_gaps_closed_at_once_decide_one_by_one() {
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let clips: Vec<ClipId> = [(0, 20), (20, 20), (40, 20), (60, 20), (80, 40)].iter().map(|&(start, dur)| fx.put(v1, start, dur, 0)).collect();
    // it moves as the first gap closes and runs through the second one
    fx.put(a1, 45, 55, 0);
    let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
    for (start, dur, text) in [(25, 8, "first gap"), (62, 8, "second gap"), (90, 8, "after")] {
        fx.add_caption(c1, start, dur, text);
    }
    ripple_delete_items(&mut fx.seq, &[clips[1], clips[3]]).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 20), (20, 20), (40, 40)]);
    assert_eq!(fx.caption_spans(c1), caps(&[(42, 8, "second gap"), (70, 8, "after")]));
}

/// A deleted sound counts as one that moves: its captions go with the stretch, also over music that runs through, and
/// also where it is typed Dialogue. Deleted music does not count.
#[test]
fn captions_of_a_deleted_sound_go_with_its_time() {
    for (deleted, bed) in [(None, None), (Some(AudioType::Dialogue), None), (Some(AudioType::Dialogue), Some(AudioType::Music)), (Some(AudioType::Music), None)]
    {
        let mut fx = Fx::new();
        let (v1, a1, a2) = (fx.v(0), fx.a(0), fx.a(1));
        fx.put(v1, 0, 20, 0);
        let clip = fx.put(v1, 20, 20, 0);
        fx.put(v1, 40, 80, 0);
        fx.put(a1, 0, 120, 0);
        let sound = fx.put(a2, 20, 20, 0);
        for (track, kind) in [(0, bed), (1, deleted)] {
            if let Some(kind) = kind {
                typed(&mut fx, track, kind);
            }
        }
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        let words = [(5, 10, "before"), (25, 8, "gone"), (50, 10, "after")];
        for (start, dur, text) in words {
            fx.add_caption(c1, start, dur, text);
        }
        ripple_delete_items(&mut fx.seq, &[clip, sound]).unwrap();
        let expected = if deleted == Some(AudioType::Music) { caps(&words) } else { caps(&[(5, 10, "before"), (30, 10, "after")]) };
        assert_eq!(fx.caption_spans(c1), expected, "deleted {deleted:?}, bed {bed:?}");
    }
}

/// Numbers for the random edits below, the same in every run.
struct Dice(u64);

impl Dice {
    fn pick(&mut self, from: i64, to: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        from + (self.0 % (to - from) as u64) as i64
    }
    fn coin(&mut self) -> bool {
        self.pick(0, 2) == 1
    }
}

/// Whenever untyped sound moves and nothing is typed, the whole sequence comes out as by the rule in use before captions
/// looked at sound: over random clips, links, locks and edges between frames, with captions anywhere, in pauses and
/// longer than any word.
#[test]
fn untyped_sound_that_moves_leaves_the_time_rule_as_it_was() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let mut done = [0; 2];
    for round in 0..6000 {
        let mut fx = Fx::new();
        fx.add_audio_tracks(3);
        let tracks: Vec<TrackId> = fx.seq.all_tracks().map(|t| t.id).collect();
        let last = fx.a(2);
        let mut clips = Vec::new();
        for &track in tracks.iter().filter(|t| **t != last) {
            let sound = fx.seq.track(track).unwrap().kind == TrackKind::Audio;
            let mut at = dice.pick(0, 40);
            while at < 200 {
                let dur = dice.pick(5, 60);
                let id = fx.put(track, at, dur, 0);
                let item = fx.seq.find_item_mut(id).unwrap().1;
                item.link = dice.coin().then(|| dice.pick(1, 6) as u64);
                item.enabled = dice.pick(0, 6) > 0;
                if sound && dice.pick(0, 4) == 0 {
                    item.start += Tick(R.frame_duration().0 / 2);
                    item.duration -= Tick(R.frame_duration().0 / 2);
                }
                clips.push(id);
                at += dur + if dice.coin() { 0 } else { dice.pick(1, 30) };
            }
            let hold = dice.pick(0, 8);
            let track = fx.seq.track_mut(track).unwrap();
            (track.locked, track.sync_lock, track.muted) = (hold == 0, hold != 1, hold == 2);
        }
        // untyped, after everything: it moves with every gap
        fx.put(last, 300, 20, 0);
        for name in ["C1", "C2"] {
            let track = fx.add_caption_track(name, CaptionFormat::Subtitle);
            let mut at = dice.pick(0, 30);
            while at < 330 {
                let dur = if dice.pick(0, 4) == 0 { dice.pick(30, 90) } else { dice.pick(1, 20) };
                fx.add_caption(track, at, dur, &format!("{at}"));
                at += dur + dice.pick(0, 15);
            }
        }
        let mut reference = fx.seq.clone();
        let close = dice.coin();
        let (got, expected) = if close {
            // a place where a gap closes, if a few throws find one
            let mut place = || (tracks[dice.pick(0, tracks.len() as i64) as usize], f(dice.pick(0, 200)));
            let closes = |(track, at): &(TrackId, Tick)| time_rule::close_gap(&mut reference.clone(), *track, *at).is_ok();
            let (track, at) = (0..30).map(|_| place()).find(closes).unwrap_or((last, f(0)));
            (close_gap(&mut fx.seq, track, at).map(|r| vec![r]), time_rule::close_gap(&mut reference, track, at).map(|r| vec![r]))
        } else {
            let picked: Vec<ClipId> = (0..dice.pick(1, 4)).map(|_| clips[dice.pick(0, clips.len() as i64) as usize]).collect();
            (ripple_delete_items(&mut fx.seq, &picked), time_rule::ripple_delete_items(&mut reference, &picked))
        };
        assert_eq!(got, expected, "round {round}");
        assert_eq!(serde_json::to_value(&fx.seq).unwrap(), serde_json::to_value(&reference).unwrap(), "round {round}");
        done[usize::from(close)] += usize::from(got.is_ok());
    }
    assert!(done.iter().all(|rounds| *rounds > 300), "{done:?}");
}

/// An interview with linked sound, its cuts running before or after the picture's (J and L cuts), on one or two tracks,
/// with a narration or music that runs through on one to two more: a clip ripple deleted, or lifted and its gap closed.
/// Untyped, the captions go by time. With the interview typed Dialogue they stay on their words, whole. Only captions
/// left behind over a lifted clip can be in the way of that: then all go by time.
#[test]
fn captions_of_a_linked_interview_keep_to_their_talk() {
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    let (mut ran, mut whole) = ([0; 6], 0);
    for round in 0..3000 {
        let (beds, talk_typed) = (round % 3, round % 2 == 1);
        let (mics, beds_first) = (1 + usize::from(dice.coin()), dice.coin());
        let mut fx = Fx::new();
        fx.add_audio_tracks(mics + beds);
        let (first_mic, first_bed) = if beds_first { (beds, 0) } else { (0, mics) };
        let clips = dice.pick(3, 7) as usize;
        let mut cuts = vec![0];
        for _ in 0..clips {
            cuts.push(cuts[cuts.len() - 1] + dice.pick(30, 60));
        }
        let sound_cuts: Vec<i64> = cuts.iter().enumerate().map(|(i, cut)| if i == 0 || i == clips { *cut } else { cut + dice.pick(-9, 10) }).collect();
        for bed in 0..beds {
            fx.put(fx.a(first_bed + bed), 0, cuts[clips], 0);
        }
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        let (v1, mut linked, mut words) = (fx.v(0), Vec::new(), Vec::new());
        for i in 0..clips {
            let (from, to) = (sound_cuts[i], sound_cuts[i + 1]);
            let mut clip: Vec<ClipId> = (0..mics).map(|mic| fx.put(fx.a(first_mic + mic), from, to - from, 0)).collect();
            clip.push(fx.put(v1, cuts[i], cuts[i + 1] - cuts[i], 0));
            for id in &clip {
                fx.seq.find_item_mut(*id).unwrap().1.link = Some(500 + i as u64);
            }
            linked.push(clip);
            let mut at = from;
            while at + 4 <= to {
                let dur = dice.pick(4, 12).min(to - at);
                words.push((i, at - from, dur, fx.add_caption(c1, at, dur, &format!("{:03}", words.len()))));
                at += dur + dice.pick(0, 4);
            }
        }
        if talk_typed {
            (0..mics).for_each(|mic| typed(&mut fx, first_mic + mic, AudioType::Dialogue));
        }
        let gone = dice.pick(0, clips as i64 - 1) as usize;
        let (lifted, left_behind) = (dice.coin(), dice.coin());
        if lifted {
            delete_items(&mut fx.seq, &linked[gone]);
            if !left_behind {
                let words: HashSet<ClipId> = words.iter().filter(|word| word.0 == gone).map(|word| word.3).collect();
                fx.seq.caption_track_mut(c1).unwrap().captions.retain(|c| !words.contains(&c.id));
            }
        }
        let mut reference = fx.seq.clone();
        let done = if lifted {
            let at = f(cuts[gone] + 10);
            let _ = time_rule::close_gap(&mut reference, v1, at);
            close_gap(&mut fx.seq, v1, at).is_ok()
        } else {
            let _ = time_rule::ripple_delete_items(&mut reference, &linked[gone]);
            ripple_delete_items(&mut fx.seq, &linked[gone]).is_ok()
        };
        if !done {
            continue;
        }
        ran[round % 6] += 1;
        let captions = &fx.seq.caption_track(c1).unwrap().captions;
        assert!(captions.windows(2).all(|pair| pair[0].end() <= pair[1].start && pair[0].text < pair[1].text), "round {round}");
        let by_time = captions == &reference.caption_track(c1).unwrap().captions;
        if !talk_typed {
            assert!(by_time, "round {round}: untyped sound moves");
            continue;
        }
        if by_time && lifted && left_behind {
            continue;
        }
        whole += usize::from(!by_time);
        for &(clip, from, dur, id) in words.iter().filter(|word| word.0 != gone) {
            let start = R.frame_at(fx.seq.find_item(linked[clip][0]).unwrap().1.start);
            let now = captions.iter().find(|c| c.id == id).map(|c| (R.frame_at(c.start) - start, R.frame_at(c.duration)));
            assert_eq!(now, Some((from, dur)), "round {round}: clip {clip}");
        }
    }
    assert!(ran.iter().all(|rounds| *rounds > 100) && whole > 30, "{ran:?} {whole}");
}

/// A sound between two frames that stays has no part in how far the picture closes, and its caption keeps its frames.
#[test]
fn a_between_frames_voice_that_stays_keeps_its_captions_on_frames() {
    let half = Tick(R.frame_duration().0 / 2);
    let words = [(24, 10, "words"), (60, 10, "after")];
    let got = captions_after_a_picture_gap(&[(0, 10, 100, false)], &words, |fx| {
        let a1 = fx.a(0);
        fx.seq.track_mut(a1).unwrap().items[0].start += half;
    });
    assert_eq!(got, caps(&words));
}

/// A gap between two frames in a sound track closes fully when the captions after it are on Dialogue that stays.
#[test]
fn captions_of_a_sound_that_stays_do_not_shorten_a_sound_gap() {
    let half = Tick(R.frame_duration().0 / 2);
    let mut fx = Fx::new();
    let (a1, a2) = (fx.a(0), fx.a(1));
    fx.put(a1, 0, 100, 0);
    fx.put(a2, 0, 10, 0);
    let effect = fx.put(a2, 40, 10, 0);
    fx.seq.find_item_mut(effect).unwrap().1.start = f(20) + half;
    let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
    fx.add_caption(c1, 30, 10, "talk");
    typed(&mut fx, 0, AudioType::Dialogue);
    close_gap(&mut fx.seq, a2, f(15)).unwrap();
    assert_eq!(fx.seq.find_item(effect).unwrap().1.start, f(10));
    assert_eq!(fx.caption_spans(c1), caps(&[(30, 10, "talk")]));
}

/// A gap that ends on a sound's edge between two frames: captions still land on frames, whether one follows the gap
/// or only reaches across its end. A caption the stretch does not touch has no say, also when it is off the frames.
#[test]
fn closing_a_between_frames_sound_gap_keeps_captions_on_frames() {
    for (start, after) in [(60, (36, 10)), (30, (10, 6))] {
        let mut fx = Fx::new();
        let a1 = fx.a(0);
        fx.put(a1, 0, 10, 0);
        let sound = fx.put(a1, 40, 10, 0);
        let half = Tick(R.frame_duration().0 / 2);
        fx.seq.find_item_mut(sound).unwrap().1.start = f(34) + half;
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        fx.add_caption(c1, start, 10, "words");
        fx.add_caption(c1, 100, 10, "far later");
        fx.seq.caption_track_mut(c1).unwrap().captions[1].start += half;
        close_gap(&mut fx.seq, a1, f(20)).unwrap();
        let captions = &fx.seq.caption_track(c1).unwrap().captions;
        assert_eq!((captions[0].start, captions[0].duration), (f(after.0), f(after.1)), "caption at {start}");
        assert_eq!((captions[1].start, captions[1].duration), (f(76) + half, f(10)), "the far one moves whole frames");
        assert_eq!(fx.seq.find_item(sound).unwrap().1.start, f(10) + half, "the sound moves by the same whole frames");
    }
}

/// The same gap, left by a ripple delete of the sound in it: the caption loses whole frames from a frame on.
#[test]
fn ripple_delete_of_a_between_frames_sound_keeps_captions_on_frames() {
    let mut fx = Fx::new();
    let a1 = fx.a(0);
    let sound = fx.put(a1, 10, 24, 0);
    let half = Tick(R.frame_duration().0 / 2);
    fx.seq.find_item_mut(sound).unwrap().1.duration = f(24) + half;
    let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
    fx.add_caption(c1, 30, 10, "words");
    ripple_delete_items(&mut fx.seq, &[sound]).unwrap();
    let c = &fx.seq.caption_track(c1).unwrap().captions[0];
    assert_eq!((c.start, c.duration), (f(10), f(6)));
}

/// Less than a frame between two sounds cannot close while a caption would have to move with it.
#[test]
fn a_gap_shorter_than_a_frame_is_refused_only_when_captions_would_move() {
    for (locked, sync_lock) in [(false, true), (true, true), (false, false)] {
        let mut fx = Fx::new();
        let a1 = fx.a(0);
        fx.put(a1, 0, 10, 0);
        let sound = fx.put(a1, 40, 10, 0);
        let half = Tick(R.frame_duration().0 / 2);
        fx.seq.find_item_mut(sound).unwrap().1.start = f(10) + half;
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        fx.add_caption(c1, 60, 10, "words");
        let track = fx.seq.caption_track_mut(c1).unwrap();
        (track.locked, track.sync_lock) = (locked, sync_lock);
        let before = fx.seq.clone();
        let result = close_gap(&mut fx.seq, a1, f(10));
        if locked || !sync_lock {
            result.unwrap();
            assert_eq!(fx.seq.find_item(sound).unwrap().1.start, f(10));
            assert_eq!(fx.seq.caption_tracks, before.caption_tracks);
        } else {
            assert!(result.is_err());
            assert_eq!(fx.seq, before);
        }
    }
}

/// After a change of frame rate clips and captions can share edges that lie between two frames of the new rate. A
/// ripple then takes exactly the closed stretch out of the captions, as out of the clips.
#[test]
fn captions_off_the_frame_grid_lose_exactly_the_closed_stretch() {
    let old = |n: i64| FrameRate::FPS_25.tick_of(n);
    // the middle clip: 25 frames at 25 fps are 24 new frames, 30 are 28.8, so the closed stretch is floored
    for (delete_the_clip, middle) in [(true, 25), (false, 25), (true, 30), (false, 30)] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        let ranges = [(0, 30), (30, 30 + middle), (30 + middle, 55 + middle)];
        let clips = [0, 1, 2].map(|n| {
            let ((from, to), text) = (ranges[n], ["a", "b", "c"][n]);
            let id = fx.put(v1, from, to - from, 0);
            let mut n = fx.next;
            captions::add_caption(&mut fx.seq, c1, old(from), old(to) - old(from), text, &mut Fx::ctx(&mut n)).unwrap();
            fx.next = n;
            id
        });
        for (id, (from, to)) in clips.into_iter().zip(ranges) {
            let item = fx.seq.find_item_mut(id).unwrap().1;
            (item.start, item.duration) = (old(from), old(to) - old(from));
        }
        if delete_the_clip {
            ripple_delete_items(&mut fx.seq, &[clips[1]]).unwrap();
        } else {
            delete_items(&mut fx.seq, &[clips[1]]);
            close_gap(&mut fx.seq, v1, old(40)).unwrap();
        }
        // the later clip moves by the whole new frames of the middle one
        let moved = old(30 + middle) - R.snap(old(30 + middle) - old(30));
        let got: Vec<_> = fx.seq.caption_track(c1).unwrap().captions.iter().map(|c| (c.start, c.duration, c.text.as_str())).collect();
        assert_eq!(got, vec![(old(0), old(30), "a"), (moved, old(25), "c")], "delete the clip: {delete_the_clip}, middle: {middle}");
        assert_eq!(fx.seq.find_item(clips[2]).unwrap().1.start, moved);
    }
}

/// A caption that only ends inside a sound gap loses nothing that matters to a shift by the exact length, also when the
/// gap starts or ends between two frames: what is left of it ends on a frame, so the gap closes fully. A caption that
/// reaches from before the gap to its end would be left off the frames, so then the shift is whole frames.
#[test]
fn a_between_frames_sound_gap_closes_fully_past_captions_that_end_inside_it() {
    let half = Tick(R.frame_duration().0 / 2);
    let left = |start, dur| vec![(start, dur, "words".to_string())];
    // the gap is [10, 34.5) or [10.5, 35): where it starts, the caption, what is left of it, where the next sound lands
    let cases = [
        (f(10), (12, 18), vec![], f(10)),
        (f(10), (5, 15), left(5, 5), f(10)),
        (f(10) + half, (12, 8), vec![], f(10) + half),
        (f(10) + half, (5, 15), left(5, 5), f(10) + half),
        (f(10) + half, (5, 30), left(5, 6), f(11)),
        // less than a frame of it would be left, so it goes and has no say
        (f(10), (10, 25), vec![], f(10)),
        (f(10) + half, (10, 25), vec![], f(10) + half),
    ];
    for delete_the_sound in [true, false] {
        for (from, (start, dur), after, lands) in cases.clone() {
            let mut fx = Fx::new();
            let a1 = fx.a(0);
            let first = fx.put(a1, 0, 10, 0);
            let middle = fx.put(a1, 10, 24, 0);
            let next = fx.put(a1, 40, 10, 0);
            fx.seq.find_item_mut(first).unwrap().1.duration = from;
            let item = fx.seq.find_item_mut(middle).unwrap().1;
            (item.start, item.duration) = (from, f(24) + half);
            fx.seq.find_item_mut(next).unwrap().1.start = from + f(24) + half;
            let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
            fx.add_caption(c1, start, dur, "words");
            if delete_the_sound {
                ripple_delete_items(&mut fx.seq, &[middle]).unwrap();
            } else {
                delete_items(&mut fx.seq, &[middle]);
                close_gap(&mut fx.seq, a1, f(20)).unwrap();
            }
            let case = format!("delete the sound: {delete_the_sound}, gap from {from:?}, caption at {start} for {dur}");
            assert_eq!(fx.seq.find_item(next).unwrap().1.start, lands, "{case}");
            assert_eq!(fx.caption_spans(c1), after, "{case}");
        }
    }
}

/// At a rate with no whole-tick frame, a sound gap of exactly some whole frames closes fully when a caption follows it.
#[test]
fn a_sound_gap_of_whole_frames_closes_fully_at_a_rate_with_no_whole_tick_frame() {
    let rate = FrameRate::new(2983, 100);
    for delete_the_sound in [true, false] {
        for (from, to) in [(3, 4), (23, 43)] {
            let mut fx = Fx::new();
            fx.seq.settings.frame_rate = rate;
            let a1 = fx.a(0);
            let clips = [fx.put(a1, 0, 10, 0), fx.put(a1, 10, 10, 0), fx.put(a1, 40, 10, 0)];
            for (id, (start, end)) in clips.into_iter().zip([(0, from), (from, to), (to, to + 10)]) {
                let item = fx.seq.find_item_mut(id).unwrap().1;
                (item.start, item.duration) = (rate.tick_of(start), rate.tick_of(end) - rate.tick_of(start));
            }
            let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
            fx.add_caption(c1, 100, 10, "later");
            let caption = &mut fx.seq.caption_track_mut(c1).unwrap().captions[0];
            (caption.start, caption.duration) = (rate.tick_of(100), rate.tick_of(110) - rate.tick_of(100));
            if delete_the_sound {
                ripple_delete_items(&mut fx.seq, &[clips[1]]).unwrap();
            } else {
                delete_items(&mut fx.seq, &[clips[1]]);
                close_gap(&mut fx.seq, a1, rate.tick_of(from)).unwrap();
            }
            let case = format!("delete the sound: {delete_the_sound}, frames {from}..{to}");
            assert_eq!(fx.seq.find_item(clips[2]).unwrap().1.start, rate.tick_of(from), "{case}");
        }
    }
}

/// After a change of frame rate, a caption across the end of a sound gap that is off the frames already loses exactly
/// the closed stretch, so it is no reason to close less than the whole gap.
#[test]
fn an_off_frame_caption_across_the_gap_end_does_not_leave_a_hole() {
    let old = |n: i64| FrameRate::FPS_25.tick_of(n);
    for delete_the_sound in [true, false] {
        let mut fx = Fx::new();
        fx.seq.settings.frame_rate = FrameRate::FPS_23_976;
        let a1 = fx.a(0);
        let clips = [fx.put(a1, 0, 10, 0), fx.put(a1, 10, 10, 0), fx.put(a1, 40, 10, 0)];
        for (id, (from, to)) in clips.into_iter().zip([(0, 30), (30, 60), (60, 85)]) {
            let item = fx.seq.find_item_mut(id).unwrap().1;
            (item.start, item.duration) = (old(from), old(to) - old(from));
        }
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        fx.add_caption(c1, 55, 25, "across");
        let caption = &mut fx.seq.caption_track_mut(c1).unwrap().captions[0];
        (caption.start, caption.duration) = (old(55), old(80) - old(55));
        if delete_the_sound {
            ripple_delete_items(&mut fx.seq, &[clips[1]]).unwrap();
        } else {
            delete_items(&mut fx.seq, &[clips[1]]);
            close_gap(&mut fx.seq, a1, old(40)).unwrap();
        }
        assert_eq!(fx.seq.find_item(clips[2]).unwrap().1.start, old(30), "delete the sound: {delete_the_sound}");
        let caption = &fx.seq.caption_track(c1).unwrap().captions[0];
        assert_eq!((caption.start, caption.duration), (old(30), old(50) - old(30)), "delete the sound: {delete_the_sound}");
    }
}

/// A cut too close to a caption's edge splits nothing and takes no id, so it leaves no undo step behind.
#[test]
fn a_caption_cut_that_splits_nothing_takes_no_id() {
    let mut fx = Fx::new();
    let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
    fx.add_caption(c1, 10, 10, "words");
    let (before, mut next) = (fx.seq.clone(), fx.next);
    let t = f(10) + Tick(R.frame_duration().0 / 2);
    assert!(captions::split_captions_at(&mut fx.seq, &[], t, &mut Fx::ctx(&mut next)).is_empty());
    assert_eq!((fx.seq, next), (before, fx.next));
}

#[test]
fn reversed_trim_uses_the_handle_its_playback_direction_consumes() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    // source frames [5, 15) played backwards; the media is 1000 frames long
    let a = fx.put(v1, 30, 10, 5);
    fx.seq.find_item_mut(a).unwrap().1.reverse = true;
    let mut n = fx.next;
    // out extends into the 5 frames before source_in, not into the 985 after source_out
    let d = trim(&mut fx.seq, a, Edge::Out, TrimMode::Regular, f(20), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(5));
    let it = fx.seq.find_item(a).unwrap().1;
    assert_eq!((it.source_in, it.source_out()), (f(0), f(15)));
    // in extends into the media after source_out
    let d = trim(&mut fx.seq, a, Edge::In, TrimMode::Regular, -f(10), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, -f(10));
    let it = fx.seq.find_item(a).unwrap().1;
    assert_eq!((it.source_in, it.source_out()), (f(0), f(25)));
    fx.seq.check().unwrap();
}

#[test]
fn regular_trim_respects_neighbours_and_handles() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 5);
    fx.put(v1, 12, 10, 0);
    let mut n = fx.next;
    // out: only 2 frames of space before the neighbour
    let d = trim(&mut fx.seq, a, Edge::Out, TrimMode::Regular, f(5), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(2));
    // in: 5 frames of head handle, but item starts at 0 so no space to the left
    let d = trim(&mut fx.seq, a, Edge::In, TrimMode::Regular, -f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, Tick::ZERO);
    let d = trim(&mut fx.seq, a, Edge::In, TrimMode::Regular, f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(3));
    assert_eq!(fx.seq.find_item(a).unwrap().1.source_in, f(8));
    fx.seq.check().unwrap();
}

#[test]
fn a_graphic_extends_from_its_left_edge() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let g = fx.put(v1, 20, 10, 0);
    fx.put(v1, 0, 8, 0);
    fn ctx(n: &mut u64) -> EditCtx<'_> {
        EditCtx { next_id: n, media_duration: &|_| None, media_start: &|_| Tick::ZERO, min_duration: f(1) }
    }
    let mut n = fx.next;
    // dragging the left edge 30 frames earlier stops at the previous clip, 12 frames away
    let d = trim(&mut fx.seq, g, Edge::In, TrimMode::Regular, -f(30), &mut ctx(&mut n)).unwrap();
    assert_eq!(d, -f(12));
    let it = fx.seq.find_item(g).unwrap().1;
    assert_eq!((it.start, it.duration, it.source_in), (f(8), f(22), -f(12)));
    // a keyframe at media time 4 is still at timeline frame 24
    assert_eq!(it.effect_time_at(f(24)), f(4));
    // shrinking it back returns exactly to where it started
    trim(&mut fx.seq, g, Edge::In, TrimMode::Regular, f(12), &mut ctx(&mut n)).unwrap();
    let it = fx.seq.find_item(g).unwrap().1;
    assert_eq!((it.start, it.duration, it.source_in), (f(20), f(10), Tick::ZERO));
    // a clip with real media and no footage before it is still blocked
    let a = fx.put(fx.v(1), 20, 10, 0);
    let d = trim(&mut fx.seq, a, Edge::In, TrimMode::Regular, -f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, Tick::ZERO);
    fx.seq.check().unwrap();
}

#[test]
fn a_graphic_ripple_extends_from_its_left_edge() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let g = fx.put(v1, 20, 10, 0);
    let mut n = fx.next;
    let mut ctx = EditCtx { next_id: &mut n, media_duration: &|_| None, media_start: &|_| Tick::ZERO, min_duration: f(1) };
    let d = ripple_trim_group(&mut fx.seq, &[g], Edge::In, -f(5), &mut ctx).unwrap();
    assert_eq!(d, -f(5));
    let it = fx.seq.find_item(g).unwrap().1;
    assert_eq!((it.duration, it.source_in), (f(15), -f(5)));
    // the ripple keeps the start, so what showed at media time 4 now shows 5 frames later
    assert_eq!(it.effect_time_at(it.start + f(9)), f(4));
    fx.seq.check().unwrap();
}

/// Item 2 is a graphic (no media length); everything else is long media.
fn graphic_media(i: ItemId) -> Option<Tick> {
    if i == ItemId(2) { None } else { Some(f(1000)) }
}

fn graphic_ctx(n: &mut u64) -> EditCtx<'_> {
    EditCtx { next_id: n, media_duration: &graphic_media, media_start: &|_| Tick::ZERO, min_duration: f(1) }
}

#[test]
fn a_roll_extends_a_graphic_from_its_left_edge() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 10);
    let g = fx.put(v1, 10, 10, 0);
    fx.seq.find_item_mut(g).unwrap().1.item = ItemId(2);
    let mut n = fx.next;
    let d = roll(&mut fx.seq, a, g, -f(5), &mut graphic_ctx(&mut n)).unwrap();
    assert_eq!(d, -f(5));
    assert_eq!(fx.spans(v1), vec![(0, 5), (5, 15)]);
    let it = fx.seq.find_item(g).unwrap().1;
    assert_eq!(it.source_in, -f(5));
    // what showed at frame 12 still does
    assert_eq!(it.effect_time_at(f(12)), f(2));
    fx.seq.check().unwrap();
}

#[test]
fn a_slide_extends_a_graphic_from_its_left_edge() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    fx.put(v1, 0, 10, 10);
    let b = fx.put(v1, 10, 10, 10);
    let g = fx.put(v1, 20, 10, 0);
    fx.seq.find_item_mut(g).unwrap().1.item = ItemId(2);
    let mut n = fx.next;
    let d = slide(&mut fx.seq, b, -f(5), &mut graphic_ctx(&mut n)).unwrap();
    assert_eq!(d, -f(5));
    assert_eq!(fx.spans(v1), vec![(0, 5), (5, 10), (15, 15)]);
    let it = fx.seq.find_item(g).unwrap().1;
    assert_eq!(it.source_in, -f(5));
    assert_eq!(it.effect_time_at(f(22)), f(2));
    fx.seq.check().unwrap();
}

#[test]
fn a_slip_moves_a_stretched_graphic_by_what_was_asked() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let g = fx.put(v1, 20, 10, 0);
    fx.seq.find_item_mut(g).unwrap().1.item = ItemId(2);
    let mut n = fx.next;
    trim(&mut fx.seq, g, Edge::In, TrimMode::Regular, -f(12), &mut graphic_ctx(&mut n)).unwrap();
    assert_eq!(fx.seq.find_item(g).unwrap().1.source_in, -f(12));
    let d = slip(&mut fx.seq, g, f(1), &mut graphic_ctx(&mut n)).unwrap();
    assert_eq!(d, f(1));
    assert_eq!(fx.seq.find_item(g).unwrap().1.source_in, -f(11));
}

#[test]
fn a_slip_moves_a_frame_held_stretched_graphic_by_what_was_asked() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let g = fx.put(v1, 20, 10, 0);
    {
        let it = fx.seq.find_item_mut(g).unwrap().1;
        it.item = ItemId(2);
        it.source_in = -f(12);
        it.frame_hold = Some(Tick::ZERO);
    }
    let mut n = fx.next;
    let d = slip(&mut fx.seq, g, f(1), &mut graphic_ctx(&mut n)).unwrap();
    assert_eq!(d, f(1));
    assert_eq!(fx.seq.find_item(g).unwrap().1.source_in, -f(11));
}

#[test]
fn a_roll_extends_a_frame_held_graphic() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 10);
    let g = fx.put(v1, 10, 10, 0);
    {
        let it = fx.seq.find_item_mut(g).unwrap().1;
        it.item = ItemId(2);
        it.source_in = -f(5);
        it.frame_hold = Some(Tick::ZERO);
    }
    let mut n = fx.next;
    let d = roll(&mut fx.seq, a, g, -f(3), &mut graphic_ctx(&mut n)).unwrap();
    assert_eq!(d, -f(3));
}

#[test]
fn trim_on_a_locked_track_is_refused() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 100, 0);
    fx.seq.track_mut(v1).unwrap().locked = true;
    let mut n = fx.next;
    assert_eq!(trim(&mut fx.seq, a, Edge::Out, TrimMode::Regular, -f(20), &mut Fx::ctx(&mut n)), Err(EditError::Locked));
    assert_eq!(fx.spans(v1), vec![(0, 100)]);
}

#[test]
fn held_regular_in_trim_stops_at_previous_clip() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 15, 10, 5);
    fx.seq.find_item_mut(b).unwrap().1.frame_hold = Some(f(5));
    let mut n = fx.next;
    // 5 frames of gap: a 20 frame extension is clamped to 5 instead of overlapping the previous clip
    let d = trim(&mut fx.seq, b, Edge::In, TrimMode::Regular, -f(20), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, -f(5));
    assert_eq!(fx.spans(v1), vec![(0, 10), (10, 15)]);
    // no space left: nothing to do, and no error
    let d = trim(&mut fx.seq, b, Edge::In, TrimMode::Regular, -f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, Tick::ZERO);
    fx.seq.check().unwrap();
}

/// "Trim, stay in place": no other clip moves, and the end that is not dragged stays where it is: the left end dragged
/// keeps the clip's start, the right end dragged keeps the clip's end.
#[test]
fn an_in_place_trim_keeps_the_far_end_and_the_clips_around() {
    let mut fx = Fx::new();
    let v = fx.v(0);
    fx.put(v, 0, 10, 0);
    let b = fx.put(v, 10, 20, 100);
    fx.put(v, 40, 10, 0);
    let mut n = fx.next;
    // the left end dragged right: the beginning goes, the gap opens after the clip
    let d = trim(&mut fx.seq, b, Edge::In, TrimMode::InPlace, f(5), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(5));
    assert_eq!(fx.spans(v), vec![(0, 10), (10, 15), (40, 10)]);
    assert_eq!(fx.seq.find_item(b).unwrap().1.source_in, f(105));
    // dragged left as far as it goes: the clip grows up to the next one, never over it
    trim(&mut fx.seq, b, Edge::In, TrimMode::InPlace, f(-100), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v), vec![(0, 10), (10, 30), (40, 10)]);
    assert_eq!(fx.seq.find_item(b).unwrap().1.source_in, f(90));
    // the right end dragged left: the tail goes, the clip's end stays and the gap opens before it
    let d = trim(&mut fx.seq, b, Edge::Out, TrimMode::InPlace, f(-10), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(-10));
    assert_eq!(fx.spans(v), vec![(0, 10), (20, 20), (40, 10)]);
    assert_eq!(fx.seq.find_item(b).unwrap().1.source_in, f(90), "the media at the clip's start is the same, only its tail is gone");
    // dragged right as far as it goes: the clip grows backwards up to the clip before it, never over it
    trim(&mut fx.seq, b, Edge::Out, TrimMode::InPlace, f(100), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v), vec![(0, 10), (10, 30), (40, 10)]);
}

/// The right end's in-place trim stops where the media ends, as the left end's stops at its start: the clip's end
/// stays and its start moves back only as far as the media after its tail goes.
#[test]
fn a_right_end_in_place_trim_stops_at_the_end_of_the_media() {
    let mut fx = Fx::new();
    let v = fx.v(0);
    fx.put(v, 0, 10, 0);
    // 990 frames of media in, 20 on the timeline: ten frames of media are left after its tail
    let c = fx.put(v, 30, 20, 970);
    let mut n = fx.next;
    let d = trim(&mut fx.seq, c, Edge::Out, TrimMode::InPlace, f(100), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(10));
    assert_eq!(fx.spans(v), vec![(0, 10), (20, 30)]);
}

/// An in-place trim cannot take media from before the file starts.
#[test]
fn an_in_place_trim_stops_at_the_start_of_the_media() {
    let mut fx = Fx::new();
    let v = fx.v(0);
    let c = fx.put(v, 10, 20, 3);
    let mut n = fx.next;
    let d = trim(&mut fx.seq, c, Edge::In, TrimMode::InPlace, f(-100), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(-3));
    assert_eq!(fx.spans(v), vec![(10, 23)]);
}

#[test]
fn ripple_trim_shifts_following() {
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let a = fx.put(v1, 0, 10, 0);
    fx.put(v1, 10, 10, 0);
    fx.put(a1, 30, 5, 0);
    let mut n = fx.next;
    trim(&mut fx.seq, a, Edge::Out, TrimMode::Ripple, f(4), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 14), (14, 10)]);
    assert_eq!(fx.spans(a1), vec![(34, 5)]);
    trim(&mut fx.seq, a, Edge::In, TrimMode::Ripple, f(2), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 12), (12, 10)]);
}

#[test]
fn ripple_trim_moves_sync_locked_caption_tracks() {
    // V1: a [0,10), b [10,20). C1 has a caption over b and one before the cut; C_Locked and C_Unsynced stay put.
    let setup = || {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let a = fx.put(v1, 0, 10, 0);
        let b = fx.put(v1, 10, 10, 0);
        let c1 = fx.add_caption_track("C1", CaptionFormat::Subtitle);
        fx.add_caption(c1, 2, 4, "before");
        fx.add_caption(c1, 12, 4, "over b");
        let locked = fx.add_caption_track("C_Locked", CaptionFormat::Subtitle);
        fx.add_caption(locked, 12, 4, "locked");
        fx.seq.caption_track_mut(locked).unwrap().locked = true;
        let unsynced = fx.add_caption_track("C_Unsynced", CaptionFormat::Subtitle);
        fx.add_caption(unsynced, 12, 4, "unsynced");
        fx.seq.caption_track_mut(unsynced).unwrap().sync_lock = false;
        (fx, a, b, c1, locked, unsynced)
    };
    let untouched = |fx: &Fx, locked, unsynced| {
        assert_eq!(fx.caption_spans(locked), vec![(12, 4, "locked".into())]);
        assert_eq!(fx.caption_spans(unsynced), vec![(12, 4, "unsynced".into())]);
    };

    // trim(): a longer tail opens a gap, a shorter tail closes it, and the head edge does the same
    let (mut fx, a, b, c1, locked, unsynced) = setup();
    let mut n = fx.next;
    trim(&mut fx.seq, a, Edge::Out, TrimMode::Ripple, f(4), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.caption_spans(c1), vec![(2, 4, "before".into()), (16, 4, "over b".into())], "longer tail");
    trim(&mut fx.seq, a, Edge::Out, TrimMode::Ripple, -f(6), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.caption_spans(c1), vec![(2, 4, "before".into()), (10, 4, "over b".into())], "shorter tail");
    trim(&mut fx.seq, b, Edge::In, TrimMode::Ripple, f(2), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.caption_spans(c1), vec![(2, 4, "before".into()), (8, 4, "over b".into())], "shorter head");
    trim(&mut fx.seq, b, Edge::In, TrimMode::Ripple, -f(1), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.caption_spans(c1), vec![(2, 4, "before".into()), (9, 4, "over b".into())], "longer head");
    untouched(&fx, locked, unsynced);

    // ripple_trim_group(): the same, for one clip and for a group
    let (mut fx, a, _b, c1, locked, unsynced) = setup();
    let mut n = fx.next;
    ripple_trim_group(&mut fx.seq, &[a], Edge::Out, f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.caption_spans(c1), vec![(2, 4, "before".into()), (15, 4, "over b".into())], "longer tail");
    ripple_trim_group(&mut fx.seq, &[a], Edge::Out, -f(5), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.caption_spans(c1), vec![(2, 4, "before".into()), (10, 4, "over b".into())], "shorter tail");
    untouched(&fx, locked, unsynced);
    fx.seq.check().unwrap();
}

#[test]
fn ripple_trim_group_takes_a_split_edit_along() {
    // V1: a [0,10) then b [10,20). b's linked sound leads it by 4 on sync-locked A1: [6,20).
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let a = fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 10, 10, 0);
    let sound = fx.put(a1, 6, 14, 0);
    for c in [b, sound] {
        fx.seq.find_item_mut(c).unwrap().1.link = Some(7);
    }
    let mut n = fx.next;
    ripple_trim_group(&mut fx.seq, &[a], Edge::Out, f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(0, 13), (13, 10)], vec![(9, 14)]), "longer: the early sound follows its picture");
    ripple_trim_group(&mut fx.seq, &[a], Edge::Out, -f(5), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(0, 8), (8, 10)], vec![(4, 14)]), "shorter: it follows too");
    // the sound would start before the sequence does: refused, nothing changes
    assert!(matches!(ripple_trim_group(&mut fx.seq, &[a], Edge::Out, -f(5), &mut Fx::ctx(&mut n)), Err(EditError::SyncLockConflict(_))));
    // another clip right before the sound leaves it no room either
    fx.put(a1, 0, 4, 0);
    assert!(matches!(ripple_trim_group(&mut fx.seq, &[a], Edge::Out, -f(2), &mut Fx::ctx(&mut n)), Err(EditError::SyncLockConflict(_))));
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(0, 8), (8, 10)], vec![(0, 4), (4, 14)]), "unchanged on failure");
    // a linked clip that ends before the cut is not a split edit and stays where it is
    let early = fx.put(fx.a(1), 0, 3, 0);
    fx.seq.find_item_mut(early).unwrap().1.link = Some(7);
    ripple_trim_group(&mut fx.seq, &[a], Edge::Out, f(2), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(fx.a(1)), vec![(0, 3)]);
    fx.seq.check().unwrap();

    // In edge: V1 b [10,20), c [20,30); c's sound starts 12 early on A1: [8,30). b loses 3 at its head.
    let mut fx = Fx::new();
    let (v1, v2, a1, a2) = (fx.v(0), fx.v(1), fx.a(0), fx.a(1));
    fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 10, 10, 0);
    let c = fx.put(v1, 20, 10, 0);
    let c_sound = fx.put(a1, 8, 22, 0);
    // two more clips linked to b that the caller did not put in the group
    let b_sound = fx.put(a2, 10, 10, 0);
    let b_top = fx.put(v2, 12, 8, 0);
    for (x, link) in [(c, 7), (c_sound, 7), (b, 8), (b_sound, 8), (b_top, 8)] {
        fx.seq.find_item_mut(x).unwrap().1.link = Some(link);
    }
    let mut n = fx.next;
    ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(0, 10), (10, 7), (17, 10)], vec![(5, 22)]), "c and its early sound move up together");
    assert_eq!((fx.spans(v2), fx.spans(a2)), (vec![(9, 8)], vec![(10, 10)]), "the trimmed clip's own partners never follow");

    // a crossfade into the early sound from a clip that stays behind no longer sits on a cut: it goes
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let a = fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 10, 10, 0);
    let stays = fx.put(a1, 0, 6, 0);
    let sound = fx.put(a1, 6, 14, 0);
    for x in [b, sound] {
        fx.seq.find_item_mut(x).unwrap().1.link = Some(7);
    }
    fx.seq.track_mut(a1).unwrap().transitions = vec![Transition {
        id: TransitionId(1),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(4),
        duration: f(4),
        from: Some(stays),
        to: Some(sound),
        align: Default::default(),
        reverse: false,
    }];
    let mut n = fx.next;
    ripple_trim_group(&mut fx.seq, &[a], Edge::Out, f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(a1), vec![(0, 6), (9, 14)]);
    assert!(fx.seq.track(a1).unwrap().transitions.is_empty());
}

#[test]
fn roll_slip_slide() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 10);
    let b = fx.put(v1, 10, 10, 10);
    let c = fx.put(v1, 20, 10, 10);
    let mut n = fx.next;
    roll(&mut fx.seq, a, b, f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 13), (13, 7), (20, 10)]);
    assert_eq!(fx.seq.find_item(b).unwrap().1.source_in, f(13));
    let d = slip(&mut fx.seq, c, -f(50), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, -f(10), "slip clamps at media start");
    slide(&mut fx.seq, b, f(2), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 15), (15, 7), (22, 8)]);
    fx.seq.check().unwrap();
}

#[test]
fn slide_keeps_reversed_neighbours_content() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 30, 20);
    let b = fx.put(v1, 30, 30, 50);
    let c = fx.put(v1, 60, 30, 70);
    for id in [a, c] {
        fx.seq.find_item_mut(id).unwrap().1.reverse = true;
    }
    let mut n = fx.next;
    slide(&mut fx.seq, b, f(10), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 40), (40, 30), (70, 20)]);
    assert_eq!(fx.seq.find_item(a).unwrap().1.source_in, f(10));
    assert_eq!(fx.seq.find_item(b).unwrap().1.source_in, f(50));
    assert_eq!(fx.seq.find_item(c).unwrap().1.source_in, f(70));
    fx.seq.check().unwrap();
}

#[test]
fn transitions_stay_on_their_cuts() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 10);
    let b = fx.put(v1, 10, 10, 10);
    let c = fx.put(v1, 20, 10, 10);
    let cross = |id, start, from, to| Transition {
        id: TransitionId(id),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(start),
        duration: f(4),
        from,
        to,
        align: Default::default(),
        reverse: false,
    };
    let t = fx.seq.track_mut(v1).unwrap();
    t.transitions = vec![cross(1, 8, Some(a), Some(b)), cross(2, 18, Some(b), Some(c)), cross(3, 26, Some(c), None)];
    // every transition is centred on its cut (or ends with the clip it fades out)
    let check = |fx: &Fx, what: &str| {
        let t = fx.seq.track(v1).unwrap();
        for tr in &t.transitions {
            let cut = match tr.to {
                Some(to) => t.item(to).unwrap().start,
                None => t.item(tr.from.unwrap()).unwrap().end() - f(2),
            };
            assert_eq!(tr.start + f(2), cut, "{what}: transition {:?} left its cut", tr.id);
        }
        assert_eq!(t.transitions.len(), 3, "{what}");
    };
    let mut n = fx.next;
    trim(&mut fx.seq, a, Edge::Out, TrimMode::Ripple, f(4), &mut Fx::ctx(&mut n)).unwrap();
    check(&fx, "ripple trim out");
    trim(&mut fx.seq, b, Edge::In, TrimMode::Ripple, f(3), &mut Fx::ctx(&mut n)).unwrap();
    check(&fx, "ripple trim in");
    ripple_trim_group(&mut fx.seq, &[b], Edge::Out, -f(2), &mut Fx::ctx(&mut n)).unwrap();
    check(&fx, "ripple trim group");
    roll(&mut fx.seq, b, c, f(2), &mut Fx::ctx(&mut n)).unwrap();
    check(&fx, "roll");
    slide(&mut fx.seq, b, -f(3), &mut Fx::ctx(&mut n)).unwrap();
    check(&fx, "slide");
    set_speed(&mut fx.seq, b, 0.5, false, true, &mut Fx::ctx(&mut n)).unwrap();
    check(&fx, "ripple speed change");
    fx.seq.check().unwrap();
}

#[test]
fn fades_follow_a_regular_trim() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 10, 20, 10);
    let fade = |id, start, from, to| Transition {
        id: TransitionId(id),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(start),
        duration: f(6),
        from,
        to,
        align: Default::default(),
        reverse: false,
    };
    fx.seq.track_mut(v1).unwrap().transitions = vec![fade(1, 10, None, Some(a)), fade(2, 24, Some(a), None)];
    let spans = |fx: &Fx| fx.seq.track(v1).unwrap().transitions.iter().map(|t| (t.start, t.duration)).collect::<Vec<_>>();
    let mut n = fx.next;
    trim(&mut fx.seq, a, Edge::In, TrimMode::Regular, f(2), &mut Fx::ctx(&mut n)).unwrap();
    trim(&mut fx.seq, a, Edge::Out, TrimMode::Regular, f(4), &mut Fx::ctx(&mut n)).unwrap();
    // the fade in starts with the clip (12), the fade out ends with it (34)
    assert_eq!(spans(&fx), vec![(f(12), f(6)), (f(28), f(6))]);
    // a clip trimmed shorter than its fades keeps them inside it
    trim(&mut fx.seq, a, Edge::Out, TrimMode::Regular, -f(18), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(spans(&fx), vec![(f(12), f(4)), (f(12), f(4))]);
    fx.seq.check().unwrap();
}

#[test]
fn fades_follow_a_non_ripple_speed_change() {
    // #918: faster without ripple shortens the clip; the fade-out stays on the new out point.
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 100, 0);
    fx.seq.track_mut(v1).unwrap().transitions = vec![Transition {
        id: TransitionId(1),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(90),
        duration: f(10),
        from: Some(a),
        to: None,
        align: Default::default(),
        reverse: false,
    }];
    let mut n = fx.next;
    set_speed(&mut fx.seq, a, 2.0, false, false, &mut Fx::ctx(&mut n)).unwrap();
    let tr = &fx.seq.track(v1).unwrap().transitions[0];
    assert_eq!(fx.spans(v1), vec![(0, 50)]);
    assert_eq!((tr.start, tr.duration), (f(40), f(10)));
    fx.seq.check().unwrap();
}

#[test]
fn shortening_edits_fit_fades_on_each_affected_track() {
    #[derive(Clone, Copy, Debug)]
    enum Edit {
        Ripple,
        Roll,
        Slide,
        Stretch(Edge),
        RippleSpeed,
    }

    for (edit, expected) in [
        (Edit::Ripple, [(0, 10), (10, 3), (13, 8)]),
        (Edit::Roll, [(0, 15), (15, 3), (18, 8)]),
        (Edit::Slide, [(0, 15), (15, 8), (23, 3)]),
        (Edit::Stretch(Edge::In), [(0, 10), (15, 3), (18, 8)]),
        (Edit::Stretch(Edge::Out), [(0, 10), (10, 3), (18, 8)]),
        (Edit::RippleSpeed, [(0, 10), (10, 3), (13, 8)]),
    ] {
        for linked in [false, true] {
            let mut fx = Fx::new();
            let tracks = [fx.v(0), fx.a(0)];
            let tracks = if linked { &tracks[..] } else { &tracks[..1] };
            let mut items = Vec::new();
            for &track in tracks {
                let clips = [fx.put(track, 0, 10, 10), fx.put(track, 10, 8, 10), fx.put(track, 18, 8, 10)];
                let effect = filmcraft_project::find_effect(if track == fx.a(0) { "constant_power" } else { "cross_dissolve" }).unwrap();
                for (clip, start) in [(clips[1], 10), (clips[2], 18)] {
                    for (start, from, to) in [(start, None, Some(clip)), (start + 2, Some(clip), None)] {
                        fx.next += 1;
                        fx.seq.track_mut(track).unwrap().transitions.push(Transition {
                            id: TransitionId(fx.next),
                            effect: effect.instance(),
                            start: f(start),
                            duration: f(6),
                            from,
                            to,
                            align: Default::default(),
                            reverse: false,
                        });
                    }
                }
                items.push(clips);
            }
            if linked {
                for (video, audio) in items[0].into_iter().zip(items[1]) {
                    for clip in [video, audio] {
                        fx.seq.find_item_mut(clip).unwrap().1.link = Some(video.0);
                    }
                }
            }
            let middle: Vec<_> = items.iter().map(|clips| clips[1]).collect();
            let ctx = &mut Fx::ctx(&mut fx.next);
            match edit {
                Edit::Ripple if linked => assert_eq!(ripple_trim_group(&mut fx.seq, &middle, Edge::Out, -f(5), ctx).unwrap(), -f(5)),
                Edit::Ripple => assert_eq!(trim(&mut fx.seq, middle[0], Edge::Out, TrimMode::Ripple, -f(5), ctx).unwrap(), -f(5)),
                Edit::Roll => {
                    for &[left, right, _] in &items {
                        assert_eq!(roll(&mut fx.seq, left, right, f(5), ctx).unwrap(), f(5));
                    }
                }
                Edit::Slide => assert_eq!(slide_items(&mut fx.seq, &middle, f(5), ctx).unwrap(), f(5)),
                Edit::Stretch(edge) => {
                    let delta = if edge == Edge::In { f(5) } else { -f(5) };
                    rate_stretch_items(&mut fx.seq, &middle, edge, delta, ctx).unwrap();
                }
                Edit::RippleSpeed => set_speed_group(&mut fx.seq, &middle, 8.0 / 3.0, false, true, ctx).unwrap(),
            }

            for (&track, &[_, middle, next]) in tracks.iter().zip(&items) {
                assert_eq!(fx.spans(track), expected, "{edit:?}, linked={linked}");
                let track = fx.seq.track(track).unwrap();
                assert_eq!(track.transitions.len(), 4, "{edit:?}, linked={linked}");
                for clip in [middle, next] {
                    let item = track.item(clip).unwrap();
                    let fade_in = track.transitions.iter().find(|t| t.to == Some(clip)).unwrap();
                    let fade_out = track.transitions.iter().find(|t| t.from == Some(clip)).unwrap();
                    let duration = item.duration.min(f(6));
                    assert_eq!((fade_in.start, fade_in.duration), (item.start, duration), "fade in after {edit:?}, linked={linked}");
                    assert_eq!((fade_out.end(), fade_out.duration), (item.end(), duration), "fade out after {edit:?}, linked={linked}");
                }
            }
            fx.seq.check().unwrap();
        }
    }
}

/// A regular trim or a non-ripple speed change that shortens one of the two clips of a transition
/// keeps the transition within them, and its stored alignment follows where it now sits on the cut.
#[test]
fn a_transition_stays_within_its_clips_after_a_regular_trim_or_speed_change() {
    for (case, expected) in [("Out trim of the second clip", 7), ("In trim of the first clip", 9), ("speed change of the second clip", 7)] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let a = fx.put(v1, 0, 10, 10);
        let b = fx.put(v1, 10, 10, 10);
        fx.seq.track_mut(v1).unwrap().transitions = vec![Transition {
            id: TransitionId(1),
            effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
            start: f(8),
            duration: f(4),
            from: Some(a),
            to: Some(b),
            align: filmcraft_project::TransitionAlign::EndAtCut,
            reverse: false,
        }];
        let mut n = fx.next;
        match case {
            "Out trim of the second clip" => {
                trim(&mut fx.seq, b, Edge::Out, TrimMode::Regular, -f(9), &mut Fx::ctx(&mut n)).unwrap();
            }
            "In trim of the first clip" => {
                trim(&mut fx.seq, a, Edge::In, TrimMode::Regular, f(9), &mut Fx::ctx(&mut n)).unwrap();
            }
            _ => set_speed(&mut fx.seq, b, 10.0, false, false, &mut Fx::ctx(&mut n)).unwrap(),
        }
        let tr = &fx.seq.track(v1).unwrap().transitions[0];
        assert_eq!((tr.start, tr.duration), (f(expected), f(4)), "{case}");
        assert_eq!(tr.align, filmcraft_project::TransitionAlign::CenterAtCut, "{case}");
        fx.seq.check().unwrap();
    }
}

/// A regular trim that leaves the two clips of a transition shorter than it, together, shortens
/// the transition to the clips.
#[test]
fn a_regular_trim_shortens_a_transition_longer_than_its_clips() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 2, 10);
    let b = fx.put(v1, 2, 10, 10);
    fx.seq.track_mut(v1).unwrap().transitions = vec![Transition {
        id: TransitionId(1),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(0),
        duration: f(4),
        from: Some(a),
        to: Some(b),
        align: filmcraft_project::TransitionAlign::StartAtCut,
        reverse: false,
    }];
    let mut n = fx.next;
    trim(&mut fx.seq, b, Edge::Out, TrimMode::Regular, -f(9), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 2), (2, 1)]);
    let tr = &fx.seq.track(v1).unwrap().transitions[0];
    assert_eq!((tr.start, tr.duration), (f(0), f(3)), "the transition covers both clips and no more");
    assert_eq!(tr.align, filmcraft_project::TransitionAlign::CenterAtCut);
    fx.seq.check().unwrap();
}

/// A crossfade needs both clips and their cut; a fade needs only its clip.
#[test]
fn orphan_transitions_are_ones_whose_clips_are_gone_or_apart() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 10, 10, 0);
    let c = fx.put(v1, 25, 10, 0);
    let tr = |id, from, to| Transition {
        id: TransitionId(id),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(8),
        duration: f(4),
        from,
        to,
        align: Default::default(),
        reverse: false,
    };
    let t = fx.seq.track_mut(v1).unwrap();
    t.transitions = vec![
        tr(1, Some(a), Some(b)),        // on the a|b cut: stays
        tr(2, Some(b), Some(c)),        // b and c are 5 frames apart: goes
        tr(3, Some(c), None),           // fade out of c: stays
        tr(4, Some(ClipId(999)), None), // its clip is gone: goes
        tr(5, None, None),              // joins nothing: goes
    ];
    remove_orphan_transitions(t);
    assert_eq!(t.transitions.iter().map(|x| x.id.0).collect::<Vec<_>>(), vec![1, 3]);
}

#[test]
fn transitions_travel_with_moved_clips() {
    // V1: a [0,10) fading in, b [10,20), c [20,30); b→c crossfade, c fading out
    let mut fx = Fx::new();
    let (v1, v2) = (fx.v(0), fx.v(1));
    let a = fx.put(v1, 0, 10, 10);
    let b = fx.put(v1, 10, 10, 10);
    let c = fx.put(v1, 20, 10, 10);
    let tr = |id, start, from, to| Transition {
        id: TransitionId(id),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(start),
        duration: f(4),
        from,
        to,
        align: Default::default(),
        reverse: false,
    };
    fx.seq.track_mut(v1).unwrap().transitions = vec![tr(1, 0, None, Some(a)), tr(2, 18, Some(b), Some(c)), tr(3, 26, Some(c), None)];
    let at = |fx: &Fx, track: TrackId| -> Vec<(u64, i64)> { fx.seq.track(track).unwrap().transitions.iter().map(|t| (t.id.0, R.frame_at(t.start))).collect() };
    let mut n = fx.next;
    // a fade at a clip's edge goes with it, to another track too
    move_items(&mut fx.seq, &[(a, v2, f(40))], false, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((at(&fx, v1), at(&fx, v2)), (vec![(2, 18), (3, 26)], vec![(1, 40)]));
    // a cut whose two clips move together keeps its transition, in an insert move as well
    move_items(&mut fx.seq, &[(b, v1, f(60)), (c, v1, f(70))], true, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(at(&fx, v1), vec![(2, 68), (3, 76)]);
    // a crossfade whose partner stays behind is dropped; the moving clip's own fade stays with it
    move_items(&mut fx.seq, &[(c, v1, f(90))], false, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(at(&fx, v1), vec![(3, 96)]);
    fx.seq.check().unwrap();
}

#[test]
fn rate_stretch_and_speed() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 0);
    let mut n = fx.next;
    let s = rate_stretch(&mut fx.seq, a, Edge::Out, f(10), &mut Fx::ctx(&mut n)).unwrap();
    assert!((s - 0.5).abs() < 1e-9);
    set_speed(&mut fx.seq, a, 2.0, false, true, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 5)]);
}

#[test]
fn speed_change_with_ripple_moves_sync_locked_captions() {
    use filmcraft_project::{Caption, CaptionFormat, CaptionTrack};
    for speed in [2.0, 0.5] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let a = fx.put(v1, 0, 10, 0);
        let later = fx.put(v1, 10, 10, 0);
        let mut tr = CaptionTrack::new(TrackId(900), "c".into(), CaptionFormat::Subtitle);
        tr.captions.push(Caption { id: ClipId(1), start: f(12), duration: f(2), text: "x".into(), speaker: None, cue_id: None, settings: String::new() });
        fx.seq.caption_tracks.push(tr);
        let mut n = fx.next;
        set_speed(&mut fx.seq, a, speed, false, true, &mut Fx::ctx(&mut n)).unwrap();
        let clip_moved = fx.seq.find_item(later).unwrap().1.start - f(10);
        assert_ne!(clip_moved, Tick::ZERO);
        let caption_moved = fx.seq.find_caption(ClipId(1)).unwrap().1.start - f(12);
        assert_eq!(caption_moved, clip_moved, "speed {speed}: the caption did not move with the later clip");
    }
}

#[test]
fn speed_change_with_ripple_retimes_the_captions_over_the_clip() {
    // a 10-frame clip with two-frame captions at 0, 3, 6 and 8, and one at 12 after the clip:
    // the speed change plays the same material faster or slower, so the captions over the clip
    // are retimed with it (none is deleted) and the later one moves with the later clips
    use filmcraft_project::{Caption, CaptionFormat, CaptionTrack};
    let half = |n: i64| Tick(f(n).0 / 2);
    for (speed, expected) in [
        (2.0, vec![(f(0), half(2)), (half(3), half(2)), (f(3), half(2)), (f(4), half(2)), (f(7), f(2))]),
        (0.5, vec![(f(0), f(4)), (f(6), f(4)), (f(12), f(4)), (f(16), f(4)), (f(22), f(2))]),
    ] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let a = fx.put(v1, 0, 10, 0);
        fx.put(v1, 10, 10, 0);
        let mut tr = CaptionTrack::new(TrackId(900), "c".into(), CaptionFormat::Subtitle);
        for (i, start) in [0, 3, 6, 8, 12].into_iter().enumerate() {
            tr.captions.push(Caption {
                id: ClipId(1 + i as u64),
                start: f(start),
                duration: f(2),
                text: "x".into(),
                speaker: None,
                cue_id: None,
                settings: String::new(),
            });
        }
        fx.seq.caption_tracks.push(tr);
        let mut n = fx.next;
        set_speed(&mut fx.seq, a, speed, false, true, &mut Fx::ctx(&mut n)).unwrap();
        let got: Vec<(Tick, Tick)> = fx.seq.caption_tracks[0].captions.iter().map(|c| (c.start, c.duration)).collect();
        assert_eq!(got, expected, "speed {speed}");
    }
}

#[test]
fn linked_speed_change_retimes_each_caption_with_its_own_clip() {
    // a split edit: picture [0,10), its sound [0,14), later clips after both, and a caption at
    // [12,14) over the sound only. At 2x the sound plays in [0,7) and at 0.5x in [0,28), so the
    // caption is retimed to [6,7) or [24,28) with it, whichever member of the group comes first.
    use filmcraft_project::{Caption, CaptionFormat, CaptionTrack};
    for (speed, order, expected) in [(2.0, false, (f(6), f(1))), (2.0, true, (f(6), f(1))), (0.5, false, (f(24), f(4))), (0.5, true, (f(24), f(4)))] {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        let a = fx.put(v1, 0, 10, 0);
        fx.put(v1, 10, 10, 0);
        let sound = fx.put(a1, 0, 14, 0);
        fx.put(a1, 14, 10, 0);
        let mut tr = CaptionTrack::new(TrackId(900), "c".into(), CaptionFormat::Subtitle);
        tr.captions.push(Caption { id: ClipId(1), start: f(12), duration: f(2), text: "x".into(), speaker: None, cue_id: None, settings: String::new() });
        fx.seq.caption_tracks.push(tr);
        let group = if order { [sound, a] } else { [a, sound] };
        let mut n = fx.next;
        set_speed_group(&mut fx.seq, &group, speed, false, true, &mut Fx::ctx(&mut n)).unwrap();
        let c = fx.seq.find_caption(ClipId(1)).unwrap().1;
        assert_eq!((c.start, c.duration), expected, "speed {speed}, sound first: {order}");
    }
    // the sound starts 10 frames before the picture: sound [0,50), picture [10,60), captions at
    // [0,8), [8,12) and [12,20). At 0.5x the sound plays in [0,100), and the captions stay in
    // order with it, none lost
    for order in [false, true] {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        let a = fx.put(v1, 10, 50, 0);
        fx.put(v1, 60, 10, 0);
        let sound = fx.put(a1, 0, 50, 0);
        fx.put(a1, 50, 10, 0);
        let mut tr = CaptionTrack::new(TrackId(900), "c".into(), CaptionFormat::Subtitle);
        for (i, (start, len)) in [(0, 8), (8, 4), (12, 8)].into_iter().enumerate() {
            tr.captions.push(Caption {
                id: ClipId(1 + i as u64),
                start: f(start),
                duration: f(len),
                text: "x".into(),
                speaker: None,
                cue_id: None,
                settings: String::new(),
            });
        }
        fx.seq.caption_tracks.push(tr);
        let group = if order { [sound, a] } else { [a, sound] };
        let mut n = fx.next;
        set_speed_group(&mut fx.seq, &group, 0.5, false, true, &mut Fx::ctx(&mut n)).unwrap();
        let got: Vec<(Tick, Tick)> = fx.seq.caption_tracks[0].captions.iter().map(|c| (c.start, c.duration)).collect();
        assert_eq!(got, vec![(f(0), f(16)), (f(16), f(8)), (f(24), f(16))], "sound first: {order}");
    }
}

#[test]
fn linked_rate_stretch_uses_the_tighter_neighbour() {
    // picture and sound are 60 frames; a later clip on A1 starts at 70, so the sound has only 10
    // frames of room. Stretching the pair +20 must not leave the picture at 80f / 0.75x and the
    // sound at 70f / 6/7x while still linked.
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let pic = fx.put(v1, 0, 60, 0);
    let snd = fx.put(a1, 0, 60, 0);
    fx.put(a1, 70, 10, 0);
    for c in [pic, snd] {
        fx.seq.find_item_mut(c).unwrap().1.link = Some(1);
    }
    let mut n = fx.next;
    let speed = rate_stretch_items(&mut fx.seq, &[pic, snd], Edge::Out, f(20), &mut Fx::ctx(&mut n)).unwrap();
    assert!((speed - 60.0 / 70.0).abs() < 1e-9);
    let (p, s) = (fx.seq.find_item(pic).unwrap().1, fx.seq.find_item(snd).unwrap().1);
    assert_eq!((R.frame_at(p.duration), R.frame_at(s.duration)), (70, 70));
    assert!((p.speed - s.speed).abs() < 1e-12);
    assert_eq!(fx.spans(a1), vec![(0, 70), (70, 10)]);
    fx.seq.check().unwrap();
}

#[test]
fn clamped_rate_stretch_keeps_multicam_fade_continuity() {
    let mut fx = Fx::new();
    let (video, audio) = (fx.v(0), fx.a(0));
    let picture = fx.put(video, 0, 8, 0);
    let first = fx.put(audio, 0, 8, 0);
    let second = fx.put(audio, 8, 6, 0);
    let picture_item = fx.seq.find_item_mut(picture).unwrap().1;
    picture_item.link = Some(first.0);
    picture_item.speed = -1.25;
    picture_item.reverse = true;

    let track = fx.seq.track_mut(audio).unwrap();
    let first_item = track.item_mut(first).unwrap();
    first_item.link = Some(first.0);
    first_item.multicam = Some(filmcraft_project::MulticamSel { enabled: true, angle: 0 });
    first_item.duration += Tick(1);
    first_item.speed = 0.7;
    let (cut, source_cut) = (first_item.end(), first_item.source_out());
    assert_ne!(source_cut.0 as f64 / first_item.duration.0 as f64, first_item.speed, "the rounded source span must distinguish a rewrite");
    let second_item = track.item_mut(second).unwrap();
    second_item.multicam = Some(filmcraft_project::MulticamSel { enabled: true, angle: 1 });
    second_item.start = cut;
    second_item.source_in = source_cut;
    second_item.speed = 0.7;
    let span = TimeRange::from_bounds(Tick::ZERO, second_item.end());
    track.transitions.push(Transition {
        id: TransitionId(1),
        effect: filmcraft_project::find_effect("constant_power").unwrap().instance(),
        start: Tick::ZERO,
        duration: f(18),
        from: None,
        to: Some(first),
        align: Default::default(),
        reverse: false,
    });
    assert_eq!(track.multicam_fade_span(&track.transitions[0]), Some(span));
    fx.seq.check().unwrap();
    let before = fx.seq.clone();

    for (edge, delta) in [(Edge::In, -f(3)), (Edge::Out, f(3))] {
        for (clips, expected_speed) in [(&[first][..], 0.7), (&[first, picture][..], 1.25)] {
            let mut next = fx.next;
            let actual_speed = rate_stretch_items(&mut fx.seq, clips, edge, delta, &mut Fx::ctx(&mut next)).unwrap();
            let track = fx.seq.track(audio).unwrap();
            assert_eq!(track.multicam_fade_span(&track.transitions[0]), Some(span), "the gain ramp must cross the cut");
            assert_eq!(actual_speed, expected_speed, "report the last writable clip's rate magnitude");
            assert_eq!(fx.seq, before, "no timing, direction, or stored fade change");
            assert_eq!(next, fx.next);
        }
    }
}

#[test]
fn zero_delta_rate_stretch_still_checks_missing_and_locked_clips() {
    let mut fx = Fx::new();
    let track = fx.v(0);
    let clip = fx.put(track, 0, 8, 0);
    fx.seq.track_mut(track).unwrap().locked = true;
    let missing = ClipId(999);
    let before = fx.seq.clone();
    let mut next = fx.next;
    let ctx = &mut Fx::ctx(&mut next);
    assert!(matches!(rate_stretch_items(&mut fx.seq, &[clip, missing], Edge::Out, Tick::ZERO, ctx), Err(EditError::NoItem(id)) if id == missing));
    assert_eq!(rate_stretch_items(&mut fx.seq, &[clip], Edge::Out, Tick::ZERO, ctx), Err(EditError::Locked));
    assert_eq!(fx.seq, before);
    assert_eq!(next, fx.next);
}

#[test]
fn speed_on_a_linked_group_ripples_once() {
    // V1: a [0,10), b [10,20). A1: a's sound [0,10), b's sound [10,20).
    let build = |sound_len: i64| {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        let a = fx.put(v1, 0, 10, 0);
        fx.put(v1, 10, 10, 0);
        let sound = fx.put(a1, 0, sound_len, 0);
        fx.put(a1, sound_len, 10, 0);
        (fx, a, sound)
    };
    for (speed, picture, later) in [(0.5, (0, 20), (20, 10)), (2.0, (0, 5), (5, 10))] {
        let (mut fx, a, sound) = build(10);
        let mut n = fx.next;
        set_speed_group(&mut fx.seq, &[a, sound], speed, false, true, &mut Fx::ctx(&mut n)).unwrap();
        assert_eq!((fx.spans(fx.v(0)), fx.spans(fx.a(0))), (vec![picture, later], vec![picture, later]), "{speed}");
    }
    // a split edit: the sound is 4 longer. Later clips move by the larger change, on both tracks.
    let (mut fx, a, sound) = build(14);
    let mut n = fx.next;
    set_speed_group(&mut fx.seq, &[a, sound], 0.5, false, true, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(fx.v(0)), fx.spans(fx.a(0))), (vec![(0, 20), (24, 10)], vec![(0, 28), (28, 10)]));
    let (mut fx, a, sound) = build(14);
    let mut n = fx.next;
    set_speed_group(&mut fx.seq, &[a, sound], 2.0, false, true, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(fx.v(0)), fx.spans(fx.a(0))), (vec![(0, 5), (5, 10)], vec![(0, 7), (9, 10)]));
    fx.seq.check().unwrap();
    // two clips of one track are not one group; a missing clip changes nothing
    let (mut fx, a, _) = build(10);
    let b = fx.seq.video_tracks[0].items[1].id;
    let before = fx.seq.clone();
    let mut n = fx.next;
    assert!(set_speed_group(&mut fx.seq, &[a, b], 2.0, false, true, &mut Fx::ctx(&mut n)).is_err());
    assert!(set_speed_group(&mut fx.seq, &[a, ClipId(1)], 2.0, false, true, &mut Fx::ctx(&mut n)).is_err());
    assert_eq!(fx.seq, before);
}

#[test]
fn move_with_insert_and_overwrite() {
    let mut fx = Fx::new();
    let (v1, v2) = (fx.v(0), fx.v(1));
    let a = fx.put(v1, 0, 10, 0);
    fx.put(v2, 0, 30, 0);
    let mut n = fx.next;
    move_items(&mut fx.seq, &[(a, v2, f(5))], false, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![]);
    assert_eq!(fx.spans(v2), vec![(0, 5), (5, 10), (15, 15)]);
}

#[derive(Debug, Clone)]
enum Op {
    Over(usize, i64, i64),
    Ins(usize, i64, i64),
    Razor(i64),
    Extract(i64, i64),
    TrimOut(usize, i64),
    Ripple(usize),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0usize..3, 0i64..200, 1i64..50).prop_map(|(t, s, d)| Op::Over(t, s, d)),
        (0usize..3, 0i64..200, 1i64..50).prop_map(|(t, s, d)| Op::Ins(t, s, d)),
        (0i64..250).prop_map(Op::Razor),
        (0i64..200, 1i64..30).prop_map(|(s, d)| Op::Extract(s, d)),
        (0usize..20, -20i64..20).prop_map(|(i, d)| Op::TrimOut(i, d)),
        (0usize..20).prop_map(Op::Ripple),
    ]
}

proptest! {
    #[test]
    fn never_overlaps(ops in proptest::collection::vec(op(), 1..40)) {
        let mut fx = Fx::new();
        let tracks = [fx.v(0), fx.v(1), fx.a(0)];
        for o in ops {
            let mut n = fx.next;
            match o {
                Op::Over(t, s, d) => { let it = fx.item(s, d, 0); n = fx.next; let _ = overwrite(&mut fx.seq, vec![(tracks[t], it)], &mut Fx::ctx(&mut n)); }
                Op::Ins(t, s, d) => { let it = fx.item(s, d, 0); n = fx.next; let _ = insert(&mut fx.seq, vec![(tracks[t], it)], &mut Fx::ctx(&mut n)); }
                Op::Razor(t) => { razor(&mut fx.seq, &[], f(t), &mut Fx::ctx(&mut n)); }
                Op::Extract(s, d) => { extract(&mut fx.seq, &[tracks[0]], TimeRange::new(f(s), f(d)), &mut Fx::ctx(&mut n)); }
                Op::TrimOut(i, d) => {
                    let ids: Vec<ClipId> = fx.seq.all_tracks().flat_map(|t| t.items.iter().map(|x| x.id)).collect();
                    if let Some(c) = ids.get(i) { let _ = trim(&mut fx.seq, *c, Edge::Out, TrimMode::Regular, f(d), &mut Fx::ctx(&mut n)); }
                }
                Op::Ripple(i) => {
                    let ids: Vec<ClipId> = fx.seq.all_tracks().flat_map(|t| t.items.iter().map(|x| x.id)).collect();
                    if let Some(c) = ids.get(i) { let _ = ripple_delete_items(&mut fx.seq, &[*c]); }
                }
            }
            fx.next = fx.next.max(n);
            prop_assert!(fx.seq.check().is_ok(), "{:?}", fx.seq.check());
            for t in fx.seq.all_tracks() { for i in &t.items { prop_assert!(i.start >= Tick::ZERO); } }
        }
    }

    #[test]
    fn insert_then_extract_is_identity(s in 0i64..100, d in 1i64..40) {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        fx.put(v1, 0, 60, 0);
        fx.put(v1, 70, 30, 100);
        fx.put(a1, 10, 80, 0);
        let before: Vec<Vec<(i64, i64)>> = [v1, a1].iter().map(|t| fx.spans(*t)).collect();
        let it = fx.item(s, d, 0);
        let mut n = fx.next;
        insert(&mut fx.seq, vec![(v1, it)], &mut Fx::ctx(&mut n)).unwrap();
        extract(&mut fx.seq, &[v1], TimeRange::new(f(s), f(d)), &mut Fx::ctx(&mut n));
        // content ranges are identical after merging split pieces
        for (k, t) in [v1, a1].iter().enumerate() {
            let merged = merge(fx.spans(*t));
            prop_assert_eq!(merged, merge(before[k].clone()));
        }
    }
}

fn merge(v: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (s, d) in v {
        if let Some(last) = out.last_mut()
            && last.0 + last.1 == s
        {
            last.1 += d;
            continue;
        }
        out.push((s, d));
    }
    out
}

#[test]
fn unused_kind_import() {
    let _ = TrackKind::Video;
}

#[test]
fn hostile_speeds_are_refused_or_clamped_never_overflow() {
    // a tiny speed used to saturate the new duration to i64::MAX, then the ripple shift overflowed
    for speed in [1e-7, 1e-300, f64::MIN_POSITIVE, f64::NAN, f64::INFINITY, -1.0, 0.0] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let a = fx.put(v1, 0, 10, 10);
        let _b = fx.put(v1, 10, 10, 10);
        let before = fx.seq.clone();
        let mut n = fx.next;
        let r = set_speed_group(&mut fx.seq, &[a], speed, false, true, &mut Fx::ctx(&mut n));
        match r {
            Ok(()) => fx.seq.check().unwrap(),
            Err(_) => assert_eq!(format!("{:?}", fx.seq), format!("{before:?}"), "{speed}: a refused edit changes nothing"),
        }
    }
}

#[test]
fn shorter_head_into_an_l_cut_keeps_the_earlier_sound_where_it_is() {
    // V1: a [0,10), b [10,20), c [20,30). a's sound on sync-locked A1 runs 3 into b: [0,13) (an L
    // cut). b loses 3 at its head: a never moves, so its sound stays and the L cut still ends at 13.
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let a = fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 10, 10, 0);
    fx.put(v1, 20, 10, 0);
    let a_sound = fx.put(a1, 0, 13, 0);
    for x in [a, a_sound] {
        fx.seq.find_item_mut(x).unwrap().1.link = Some(7);
    }
    let mut n = fx.next;
    ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(0, 10), (10, 7), (17, 10)], vec![(0, 13)]));
    fx.seq.check().unwrap();

    // later material on A1 moves up with the pictures; landing on the L cut's sound refuses
    let later = fx.put(a1, 15, 5, 0);
    assert!(matches!(ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n)), Err(EditError::SyncLockConflict(_))));
    assert_eq!(fx.spans(a1), vec![(0, 13), (15, 5)], "unchanged on failure");
    fx.seq.find_item_mut(later).unwrap().1.start = f(20);
    ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(2), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(0, 10), (10, 5), (15, 10)], vec![(0, 13), (18, 5)]));

    // unlinked material across the cut (a music bed) still refuses
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 10, 10, 0);
    fx.put(a1, 0, 13, 0);
    let mut n = fx.next;
    assert!(matches!(ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n)), Err(EditError::SyncLockConflict(_))));
    // so does a link with no partner left
    fx.seq.track_mut(a1).unwrap().items[0].link = Some(9);
    assert!(matches!(ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n)), Err(EditError::SyncLockConflict(_))));

    // a linked cutaway across the cut whose own partner reaches past it too is no L cut: it refuses
    let mut fx = Fx::new();
    let (v1, v2, a1) = (fx.v(0), fx.v(1), fx.a(0));
    fx.put(v1, 0, 10, 0);
    let b = fx.put(v1, 10, 10, 0);
    fx.put(v1, 20, 10, 0);
    let x = fx.put(v2, 5, 20, 0);
    let xs = fx.put(a1, 5, 20, 0);
    for c in [x, xs] {
        fx.seq.find_item_mut(c).unwrap().1.link = Some(7);
    }
    let mut n = fx.next;
    assert!(matches!(ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n)), Err(EditError::SyncLockConflict(_))));
}

#[test]
fn shorter_head_closes_the_stretch_after_the_cut_on_sync_locked_tracks() {
    // V1: a [0,10), b [10,20). a's sound on sync-locked A1 runs up to the cut: [0,10). b loses 3 at
    // its head; the stretch that closes is [10,13), where A1 is empty, so nothing refuses.
    for group in [false, true] {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        fx.put(v1, 0, 10, 0);
        let b = fx.put(v1, 10, 10, 0);
        fx.put(v1, 20, 10, 0);
        fx.put(a1, 0, 10, 0);
        let later = fx.put(a1, 20, 5, 0);
        let mut n = fx.next;
        if group {
            ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n)).unwrap();
        } else {
            trim(&mut fx.seq, b, Edge::In, TrimMode::Ripple, f(3), &mut Fx::ctx(&mut n)).unwrap();
        }
        assert_eq!((fx.spans(v1), fx.spans(a1)), (vec![(0, 10), (10, 7), (17, 10)], vec![(0, 10), (17, 5)]), "group {group}");
        // material inside the stretch that closes still refuses
        fx.seq.find_item_mut(later).unwrap().1.start = f(11);
        let r = if group {
            ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(2), &mut Fx::ctx(&mut n))
        } else {
            trim(&mut fx.seq, b, Edge::In, TrimMode::Ripple, f(2), &mut Fx::ctx(&mut n))
        };
        assert!(matches!(r, Err(EditError::SyncLockConflict(_))), "group {group}");
    }
    // a clip on a sync-locked track that starts at the cut stays put while the pictures after it move
    // up: only the stretch after the cut sees it (the old stretch, before the cut, let it through)
    for group in [false, true] {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        fx.put(v1, 0, 10, 0);
        let b = fx.put(v1, 10, 10, 0);
        fx.put(v1, 20, 10, 0);
        fx.put(a1, 10, 5, 0);
        let mut n = fx.next;
        let r = if group {
            ripple_trim_group(&mut fx.seq, &[b], Edge::In, f(3), &mut Fx::ctx(&mut n))
        } else {
            trim(&mut fx.seq, b, Edge::In, TrimMode::Ripple, f(3), &mut Fx::ctx(&mut n))
        };
        assert!(matches!(r, Err(EditError::SyncLockConflict(_))), "group {group}");
        assert_eq!(fx.spans(v1), vec![(0, 10), (10, 10), (20, 10)], "unchanged on failure");
    }
}

#[test]
fn roll_reversed_clips_keeps_media_mapping() {
    let mut fx = Fx::new();
    let v = fx.v(0);
    let mut a = fx.item(0, 30, 20);
    a.reverse = true;
    let mut b = fx.item(30, 30, 50);
    b.reverse = true;
    let (ia, ib) = (a.id, b.id);
    fx.seq.track_mut(v).unwrap().items.extend([a, b]);
    let mut n = 0;
    roll(&mut fx.seq, ia, ib, f(10), &mut Fx::ctx(&mut n)).unwrap();
    let (_, l) = fx.seq.find_item(ia).unwrap();
    assert_eq!((l.start, l.duration, l.source_in), (f(0), f(40), f(10)));
    let (_, r) = fx.seq.find_item(ib).unwrap();
    assert_eq!((r.start, r.duration, r.source_in), (f(40), f(20), f(50)));
}

/// A rolling edit moves the transition on its cut with the cut, and stops where the transition
/// would leave one of its two clips.
#[test]
fn roll_keeps_the_transition_on_its_clips() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 10);
    let b = fx.put(v1, 10, 10, 10);
    fx.seq.track_mut(v1).unwrap().transitions = vec![Transition {
        id: TransitionId(1),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(8),
        duration: f(4),
        from: Some(a),
        to: Some(b),
        align: Default::default(),
        reverse: false,
    }];
    let mut n = fx.next;
    // left: the transition reaches the sequence start after 8 frames, not the 9 the clips allow
    assert_eq!(roll(&mut fx.seq, a, b, -f(9), &mut Fx::ctx(&mut n)).unwrap(), -f(8));
    assert_eq!(fx.spans(v1), vec![(0, 2), (2, 18)]);
    let tr = &fx.seq.track(v1).unwrap().transitions[0];
    assert_eq!((tr.start, tr.duration), (f(0), f(4)), "the transition moved with the cut");
    // right: it reaches the end of the second clip after 16 frames, not 17
    assert_eq!(roll(&mut fx.seq, a, b, f(17), &mut Fx::ctx(&mut n)).unwrap(), f(16));
    assert_eq!(fx.spans(v1), vec![(0, 18), (18, 2)]);
    let tr = &fx.seq.track(v1).unwrap().transitions[0];
    assert_eq!((tr.start, tr.duration), (f(16), f(4)));
    fx.seq.check().unwrap();
}

/// A ripple trim or a slide that moves a cut close to the start of its first clip keeps the
/// transition on that cut within its two clips, and its stored alignment follows: an End at Cut
/// transition that now crosses the cut is stored as centered (Custom Start has no variant).
#[test]
fn edits_that_move_a_cut_keep_its_transition_on_its_clips() {
    for slide_it in [false, true] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let a = fx.put(v1, 0, 10, 10);
        let b = fx.put(v1, 10, 10, 10);
        fx.put(v1, 20, 10, 10);
        fx.seq.track_mut(v1).unwrap().transitions = vec![Transition {
            id: TransitionId(1),
            effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
            start: f(6),
            duration: f(4),
            from: Some(a),
            to: Some(b),
            align: TransitionAlign::EndAtCut,
            reverse: false,
        }];
        let mut n = fx.next;
        if slide_it {
            slide(&mut fx.seq, b, -f(9), &mut Fx::ctx(&mut n)).unwrap();
        } else {
            trim(&mut fx.seq, a, Edge::Out, TrimMode::Ripple, -f(9), &mut Fx::ctx(&mut n)).unwrap();
        }
        let t = fx.seq.track(v1).unwrap();
        let (cut, a_start) = (t.item(b).unwrap().start, t.item(a).unwrap().start);
        assert_eq!(cut, f(1), "slide {slide_it}");
        let tr = &t.transitions[0];
        assert_eq!((tr.start, tr.duration), (a_start, f(4)), "slide {slide_it}: the transition starts with its first clip");
        assert_eq!(tr.align, TransitionAlign::CenterAtCut, "slide {slide_it}");
        fx.seq.check().unwrap();
    }
}

/// A ripple trim that shortens the second clip from its end leaves the cut where it is, and the
/// transition on that cut still stays within its two clips.
#[test]
fn a_ripple_trim_of_the_second_clips_end_keeps_the_transition_within_it() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 10);
    let b = fx.put(v1, 10, 10, 10);
    fx.seq.track_mut(v1).unwrap().transitions = vec![Transition {
        id: TransitionId(1),
        effect: filmcraft_project::find_effect("cross_dissolve").unwrap().instance(),
        start: f(8),
        duration: f(4),
        from: Some(a),
        to: Some(b),
        align: TransitionAlign::CenterAtCut,
        reverse: false,
    }];
    let mut n = fx.next;
    trim(&mut fx.seq, b, Edge::Out, TrimMode::Ripple, -f(9), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 10), (10, 1)]);
    let tr = &fx.seq.track(v1).unwrap().transitions[0];
    assert_eq!((tr.start, tr.duration), (f(7), f(4)), "the transition ends with the second clip");
    assert_eq!(tr.align, TransitionAlign::CenterAtCut);
    fx.seq.check().unwrap();
}

/// Razoring a clip leaves every frame showing the same media and effects animation as before,
/// including a frame hold whose effects keep animating (Hold Filters off).
#[test]
fn razor_keeps_the_media_and_effect_time_under_the_timeline() {
    for (speed, reverse, hold) in [(1.0, false, None), (2.0, false, None), (1.0, true, None), (1.0, false, Some(f(50))), (2.0, false, Some(f(50)))] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let c = fx.put(v1, 100, 40, 200);
        {
            let it = fx.seq.find_item_mut(c).unwrap().1;
            (it.speed, it.reverse, it.frame_hold) = (speed, reverse, hold);
        }
        let before = fx.seq.find_item(c).unwrap().1.clone();
        let mut n = fx.next;
        let new = razor(&mut fx.seq, &[v1], f(115), &mut Fx::ctx(&mut n));
        assert_eq!(new.len(), 1);
        let label = format!("speed {speed} reverse {reverse} hold {hold:?}");
        for t in (100..140).map(f) {
            let piece = fx.seq.track(v1).unwrap().items.iter().find(|i| i.start <= t && t < i.end()).unwrap();
            assert_eq!(piece.source_time_at(t), before.source_time_at(t), "{label}: media at {t:?}");
            assert_eq!(piece.effect_time_at(t), before.effect_time_at(t), "{label}: effects at {t:?}");
        }
    }
}

/// With Hold Filters on a frame hold is a still: its effects read the held frame, and a graphic reads
/// its layers at that time less `source_in` (Responsive Design – Time). Razoring it or trimming its
/// In edge must leave that clip-relative time alone, so the right piece keeps its `source_in`.
#[test]
fn a_held_clip_with_hold_filters_keeps_its_evaluation_origin() {
    for (speed, edit) in [(1.0, "razor"), (2.0, "razor"), (1.0, "trim in"), (1.0, "extend in")] {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let c = fx.put(v1, 100, 40, 200);
        {
            let it = fx.seq.find_item_mut(c).unwrap().1;
            (it.speed, it.frame_hold, it.hold_filters) = (speed, Some(f(220)), true);
        }
        let before = fx.seq.find_item(c).unwrap().1.clone();
        let mut n = fx.next;
        match edit {
            "razor" => assert_eq!(razor(&mut fx.seq, &[v1], f(115), &mut Fx::ctx(&mut n)).len(), 1),
            "trim in" => assert_eq!(trim(&mut fx.seq, c, Edge::In, TrimMode::Regular, f(7), &mut Fx::ctx(&mut n)).unwrap(), f(7)),
            _ => assert_eq!(trim(&mut fx.seq, c, Edge::In, TrimMode::Regular, -f(4), &mut Fx::ctx(&mut n)).unwrap(), -f(4)),
        }
        for piece in &fx.seq.track(v1).unwrap().items {
            let t = piece.start;
            assert_eq!(piece.effect_time_at(t), before.effect_time_at(t), "speed {speed} {edit}: effects");
            assert_eq!(piece.effect_time_at(t) - piece.source_in, before.effect_time_at(t) - before.source_in, "speed {speed} {edit}: clip-relative time");
        }
    }
}

/// A frame hold extended to the left has a `source_in` below zero (it keeps its effects animation
/// in place). It needs no spare media, so Roll, Slide and Slip next to it move by what was asked.
#[test]
fn edits_next_to_a_held_clip_extended_to_the_left_move_by_what_was_asked() {
    let setup = || {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let p = fx.put(v1, 10, 20, 100);
        let h = fx.put(v1, 70, 30, 0);
        fx.seq.find_item_mut(h).unwrap().1.frame_hold = Some(f(0));
        let mut n = fx.next;
        assert_eq!(trim(&mut fx.seq, h, Edge::In, TrimMode::Regular, -f(40), &mut Fx::ctx(&mut n)).unwrap(), -f(40));
        fx.next = n;
        assert!(fx.seq.find_item(h).unwrap().1.source_in < Tick::ZERO);
        (fx, p, h)
    };
    for d in [-f(5), f(5)] {
        let (mut fx, p, h) = setup();
        let mut n = fx.next;
        assert_eq!(roll(&mut fx.seq, p, h, d, &mut Fx::ctx(&mut n)).unwrap(), d, "roll {d:?}");
    }
    let (mut fx, p, _) = setup();
    let mut n = fx.next;
    assert_eq!(slide(&mut fx.seq, p, -f(5), &mut Fx::ctx(&mut n)).unwrap(), -f(5), "slide");
    for d in [f(1), -f(1)] {
        let (mut fx, _, h) = setup();
        let mut n = fx.next;
        assert_eq!(slip(&mut fx.seq, h, d, &mut Fx::ctx(&mut n)).unwrap(), d, "slip {d:?}");
    }
}

/// #374: moving an edge must not change which media sits under any timeline time the clip still
/// covers (the timeline's live trim preview draws its waveform from this item), and must leave the
/// item as the trim itself does.
#[test]
fn moving_an_edge_keeps_the_media_under_the_timeline() {
    let fx = Fx::new();
    let v1 = fx.v(0);
    for (speed, reverse, hold) in [(1.0, false, None), (2.0, false, None), (0.5, false, None), (1.0, true, None), (2.0, true, None), (1.0, false, Some(f(50)))]
    {
        for (edge, d) in [(Edge::In, f(7)), (Edge::In, -f(4)), (Edge::Out, -f(9)), (Edge::Out, f(3))] {
            let mut fresh = Fx::new();
            let c = fresh.put(v1, 100, 40, 200);
            {
                let it = fresh.seq.find_item_mut(c).unwrap().1;
                (it.speed, it.reverse, it.frame_hold) = (speed, reverse, hold);
            }
            let before = fresh.seq.find_item(c).unwrap().1.clone();
            let mut moved = before.clone();
            move_edge(&mut moved, edge, d, true);
            let label = format!("speed {speed} reverse {reverse} hold {hold:?} {edge:?} {d:?}");
            // every frame still covered shows the same media as before the move
            let mut t = moved.start.max(before.start);
            while t < moved.end().min(before.end()) {
                let (a, b) = (before.source_time_at(t), moved.source_time_at(t));
                assert!((a - b).0.abs() <= 1, "{label}: at {t:?} {a:?} became {b:?}");
                // effects animate through a hold (Hold Filters off), so they stay put too
                let (a, b) = (before.effect_time_at(t), moved.effect_time_at(t));
                assert!((a - b).0.abs() <= 1, "{label}: effects at {t:?} {a:?} became {b:?}");
                t += f(1);
            }
            // and the item is what the real (unclamped) trim makes of it
            let mut n = fresh.next;
            let got = trim(&mut fresh.seq, c, edge, TrimMode::Regular, d, &mut Fx::ctx(&mut n)).unwrap();
            assert_eq!(got, d, "{label}: not clamped");
            let trimmed = fresh.seq.find_item(c).unwrap().1;
            assert_eq!((trimmed.start, trimmed.duration, trimmed.source_in), (moved.start, moved.duration, moved.source_in), "{label}");
        }
    }
}

#[test]
fn trim_caption_shorter_than_min_duration_does_not_cross_bounds() {
    use filmcraft_project::{Caption, CaptionFormat, CaptionTrack};
    for edge in [Edge::In, Edge::Out] {
        let mut fx = Fx::new();
        let tid = TrackId(900);
        let mut tr = CaptionTrack::new(tid, "c".into(), CaptionFormat::Subtitle);
        for (id, start) in [(1, 0), (2, 1000)] {
            tr.captions.push(Caption {
                id: ClipId(id),
                start: Tick(start),
                duration: Tick(1000),
                text: "x".into(),
                speaker: None,
                cue_id: None,
                settings: String::new(),
            });
        }
        fx.seq.caption_tracks.push(tr);
        let ctx = Fx::ctx(&mut fx.next);
        let _ = crate::captions::trim_caption(&mut fx.seq, ClipId(2), edge, Tick(5), &ctx);
        let c = fx.seq.find_caption(ClipId(2)).unwrap().1;
        assert!(c.start >= Tick(1000), "{edge:?}: start moved back into previous caption: {:?}", c.start);
        assert!(c.duration >= Tick(1000), "{edge:?}: caption shrank: {:?}", c.duration);
    }
}

#[test]
fn ripple_delete_of_an_unknown_clip_changes_nothing() {
    let mut fx = Fx::new();
    let v = fx.v(0);
    let a = fx.put(v, 0, 10, 0);
    fx.put(v, 10, 10, 0);
    let before = fx.seq.clone();
    assert_eq!(ripple_delete_items(&mut fx.seq, &[a, ClipId(999_999)]), Err(EditError::NoItem(ClipId(999_999))));
    assert_eq!(fx.seq, before);
}

fn off_frame_media(_: ItemId) -> Option<Tick> {
    Some(f(100) + Tick(f(1).0 / 3))
}

/// A picture edge stays on the frame grid: a trim of a video clip asked between two frames, or stopped by media that
/// ends between two frames, lands on the whole frame inside its limit. An audio clip keeps the time it was given.
#[test]
fn a_video_trim_lands_on_a_frame_inside_its_limit() {
    for video in [true, false] {
        let mut fx = Fx::new();
        let track = if video { fx.v(0) } else { fx.a(0) };
        let clip = fx.put(track, 0, 50, 0);
        let mut n = fx.next;
        let mut ctx = EditCtx { next_id: &mut n, media_duration: &off_frame_media, media_start: &|_| Tick::ZERO, min_duration: f(1) };
        // past the media's end, which stands a third of a frame after frame 100
        let d = trim(&mut fx.seq, clip, Edge::Out, TrimMode::Regular, f(80), &mut ctx).unwrap();
        let it = fx.seq.find_item(clip).unwrap().1.clone();
        assert!(it.source_out() <= off_frame_media(ItemId(1)).unwrap(), "the clip stays inside its media");
        if video {
            assert_eq!(R.snap(it.end()), it.end(), "the picture ends on a frame: {d:?}");
            assert_eq!(it.end(), f(100), "on the last whole frame of its media");
        } else {
            assert_eq!(it.source_out(), off_frame_media(ItemId(1)).unwrap(), "the sound reaches the media's very end");
        }
        // a trim asked between two frames
        let mut ctx = EditCtx { next_id: &mut n, media_duration: &off_frame_media, media_start: &|_| Tick::ZERO, min_duration: f(1) };
        trim(&mut fx.seq, clip, Edge::In, TrimMode::Regular, f(3) + Tick(f(1).0 / 3), &mut ctx).unwrap();
        let it = fx.seq.find_item(clip).unwrap().1.clone();
        if video {
            assert_eq!(R.snap(it.start), it.start, "the picture starts on a frame");
        } else {
            assert_eq!(it.start, f(3) + Tick(f(1).0 / 3), "the sound starts where it was asked");
        }
        fx.seq.check().unwrap();
    }
}

/// A speed change keeps a picture's edges on frames: a length that is no whole number of frames at the new speed is
/// rounded to the nearest frame, and a ripple moves the later clips by whole frames. Sound alone keeps its exact length.
#[test]
fn a_speed_change_keeps_the_picture_on_frames() {
    for (video, ripple) in [(true, false), (true, true), (false, false)] {
        let mut fx = Fx::new();
        let track = if video { fx.v(0) } else { fx.a(0) };
        let clip = fx.put(track, 0, 107, 0);
        let later = fx.put(track, 300, 10, 0);
        let mut n = fx.next;
        set_speed(&mut fx.seq, clip, 2.0, false, ripple, &mut Fx::ctx(&mut n)).unwrap();
        let it = fx.seq.find_item(clip).unwrap().1.clone();
        let next = fx.seq.find_item(later).unwrap().1.clone();
        if video {
            assert_eq!(R.snap(it.end()), it.end(), "ripple {ripple}: the picture ends on a frame: {:?}", it.end());
            assert_eq!(R.snap(next.start), next.start, "ripple {ripple}: the later clip starts on a frame");
            assert!((it.duration - Tick(f(107).0 / 2)).0.abs() <= f(1).0 / 2, "ripple {ripple}: about half as long");
        } else {
            assert_eq!(it.duration, Tick(f(107).0 / 2), "the sound is exactly half as long");
        }
        fx.seq.check().unwrap();
    }
}

/// Rate Stretch with Shift on a selection: the edge the user drags lands where the pointer put it, `delta` from where it
/// was, and every other clip keeps its own fixed end (its start for an Out edge, its end for an In edge) and takes the
/// dragged clip's factor on its own length.
#[test]
fn a_group_rate_stretch_moves_the_dragged_edge_by_the_delta_and_the_others_keep_their_place() {
    let mut fx = Fx::new();
    let (v1, v2) = (fx.v(0), fx.v(1));
    let a = fx.put(v1, 0, 48, 0);
    let b = fx.put(v2, 60, 48, 0);
    let mut n = fx.next;
    rate_stretch_group(&mut fx.seq, &[a, b], b, Edge::Out, f(24), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v2), vec![(60, 72)], "the dragged clip's Out edge goes from 108 to 132");
    assert_eq!(fx.spans(v1), vec![(0, 72)], "the other clip keeps its start and takes the same factor, 72/48");
    fx.seq.check().unwrap();

    let mut fx = Fx::new();
    let (v1, v2) = (fx.v(0), fx.v(1));
    let a = fx.put(v1, 48, 48, 0);
    let b = fx.put(v2, 120, 48, 0);
    let mut n = fx.next;
    rate_stretch_group(&mut fx.seq, &[a, b], a, Edge::In, f(-24), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(24, 72)], "the dragged clip's In edge goes from 48 to 24, its end stays");
    assert_eq!(fx.spans(v2), vec![(96, 72)], "the other clip keeps its end, 168, and is 72/48 as long");
    fx.seq.check().unwrap();
}

/// Clips that touch cannot be made longer together: the one before would run into the next, so nothing moves. Made
/// shorter, each keeps its start and a gap opens between them.
#[test]
fn a_group_rate_stretch_of_touching_clips_stops_when_lengthening_and_leaves_a_gap_when_shortening() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 48, 0);
    let b = fx.put(v1, 48, 48, 0);
    let before = fx.seq.clone();
    let mut n = fx.next;
    rate_stretch_group(&mut fx.seq, &[a, b], b, Edge::Out, f(24), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.seq, before, "the first clip would run into the second: nothing moves");
    rate_stretch_group(&mut fx.seq, &[a, b], b, Edge::Out, f(-24), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 24), (48, 24)], "each keeps its start and is half as long");
    fx.seq.check().unwrap();
}

/// A selected clip stays on its own side of a clip the selection does not hold: the stretch stops before it instead of
/// carrying the selected clip past it, and the other clips take the factor that fits.
#[test]
fn a_group_rate_stretch_does_not_carry_a_clip_past_one_it_does_not_hold() {
    let mut fx = Fx::new();
    let (v1, v2) = (fx.v(0), fx.v(1));
    let a = fx.put(v1, 0, 10, 0);
    fx.put(v1, 25, 5, 0);
    let b = fx.put(v2, 20, 10, 0);
    let mut n = fx.next;
    rate_stretch_group(&mut fx.seq, &[a, b], a, Edge::Out, f(20), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(fx.spans(v1), vec![(0, 25), (25, 5)], "A ends at 25, where the clip it does not hold starts");
    assert_eq!(fx.spans(v2), vec![(20, 25)], "B keeps its start and takes the same factor, 2.5");
    fx.seq.check().unwrap();
}

/// Edges round to frames, so a longer stretch can fit where a shorter one does not: a one-frame clip of the group
/// rounds to no frame at one length of the dragged clip and to one frame at the next. The stretch is the longest that fits,
/// not the one a halving search lands on.
#[test]
fn a_group_rate_stretch_takes_the_longest_stretch_that_fits() {
    let mut fx = Fx::new();
    let (v1, v2) = (fx.v(0), fx.v(1));
    let lead = fx.put(v1, 0, 10, 0);
    let short = fx.put(v2, 2, 1, 0);
    let mut n = fx.next;
    rate_stretch_group(&mut fx.seq, &[lead, short], lead, Edge::Out, f(-9), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!((fx.spans(v1), fx.spans(v2)), (vec![(0, 6)], vec![(2, 1)]), "four frames shorter: five would leave the short clip no frame");
}

/// A sound that starts between two frames before the pictures of the block: the pictures still start and end on frames,
/// the sound keeps its start, and a stretch of no whole frame changes nothing.
#[test]
fn a_group_rate_stretch_keeps_pictures_on_frames_and_a_zero_stretch_changes_nothing() {
    let mut fx = Fx::new();
    let (v1, a1) = (fx.v(0), fx.a(0));
    let snd = fx.put(a1, 2, 28, 0);
    let pic = fx.put(v1, 4, 20, 0);
    let between = f(2) + Tick(f(1).0 / 3);
    {
        let (_, it) = fx.seq.find_item_mut(snd).unwrap();
        it.duration = it.end() - between;
        it.start = between;
    }
    let before = fx.seq.clone();
    let mut n = fx.next;
    for delta in [Tick::ZERO, Tick(f(1).0 / 2)] {
        rate_stretch_group(&mut fx.seq, &[snd, pic], pic, Edge::Out, delta, &mut Fx::ctx(&mut n)).unwrap();
        assert_eq!(fx.seq, before, "a stretch of {delta:?} is no whole frame: nothing moves");
    }
    rate_stretch_group(&mut fx.seq, &[snd, pic], pic, Edge::Out, f(10), &mut Fx::ctx(&mut n)).unwrap();
    let p = fx.seq.find_item(pic).unwrap().1.clone();
    assert_eq!((p.start.0 % f(1).0, p.end().0 % f(1).0), (0, 0), "the picture starts and ends on frames: {:?} to {:?}", p.start, p.end());
    assert_eq!(p.end(), f(34), "the dragged edge moves by the delta");
    assert_eq!(fx.seq.find_item(snd).unwrap().1.start, between, "the sound keeps its start, the block's fixed end");
}

/// A block that touches a clip it does not hold cannot grow: a request eight times as far costs about as many tries as a
/// short one, so the caller's delta does not decide how long the edit keeps the session busy.
#[test]
fn a_blocked_group_rate_stretch_does_not_try_every_frame_of_the_request() {
    let tries = |frames: i64| {
        let mut fx = Fx::new();
        let v1 = fx.v(0);
        let a = fx.put(v1, 0, 48, 0);
        let b = fx.put(v1, 48, 48, 0);
        fx.put(v1, 96, 48, 0);
        let before = fx.seq.clone();
        let mut n = fx.next;
        GROUP_STRETCH_TRIES.with(|t| t.set(0));
        rate_stretch_group(&mut fx.seq, &[a, b], b, Edge::Out, f(frames), &mut Fx::ctx(&mut n)).unwrap();
        assert_eq!(fx.seq, before, "the block touches the clip after it: nothing moves");
        GROUP_STRETCH_TRIES.with(std::cell::Cell::get)
    };
    let (short, long) = (tries(100), tries(800));
    assert!(long < 2 * short, "8x the request: {short} tries, then {long}");
}

/// At a rate whose frame is no whole number of ticks (13, 23, 29 fps) a group stretch still starts and ends every
/// picture on a frame boundary, and the dragged edge moves by whole frames.
#[test]
fn a_group_rate_stretch_lands_on_frames_at_a_rate_with_no_whole_tick_frame() {
    for fps in [13, 23, 29] {
        let rate = FrameRate::new(fps, 1);
        let mut fx = Fx::new();
        fx.seq.settings.frame_rate = rate;
        let (v1, v2) = (fx.v(0), fx.v(1));
        let a = fx.put(v1, 0, 48, 0);
        let b = fx.put(v2, 48, 48, 0);
        for (clip, from, to) in [(a, 0, 1001), (b, 1001, 2003)] {
            let (_, it) = fx.seq.find_item_mut(clip).unwrap();
            it.start = rate.tick_of(from);
            it.duration = rate.tick_of(to) - it.start;
        }
        let mut n = fx.next;
        let delta = rate.tick_of(2003 + 500) - rate.tick_of(2003);
        rate_stretch_group(&mut fx.seq, &[a, b], b, Edge::Out, delta, &mut Fx::ctx(&mut n)).unwrap();
        for clip in [a, b] {
            let it = fx.seq.find_item(clip).unwrap().1;
            for t in [it.start, it.end()] {
                assert_eq!(rate.snap(t), t, "{fps} fps: {t:?} is on a frame boundary");
            }
        }
        let end = fx.seq.find_item(b).unwrap().1.end();
        assert_eq!(rate.frame_at(end), 2503, "{fps} fps: the dragged edge moved by the whole frames of the delta");
        fx.seq.check().unwrap();
    }
}

/// Trim with Overwrite (Option held on an edge): the edge goes past the clip beside it and takes its place, on either
/// side; a clip covered whole is removed; the media's end and the start of the sequence still stop it.
#[test]
fn an_overwrite_trim_goes_over_the_clips_beside_it() {
    let mut fx = Fx::new();
    let v1 = fx.v(0);
    let a = fx.put(v1, 0, 10, 40);
    let b = fx.put(v1, 10, 10, 40);
    let c = fx.put(v1, 20, 10, 40);
    let mut n = fx.next;
    let d = trim(&mut fx.seq, b, Edge::Out, TrimMode::Overwrite, f(4), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(4));
    assert_eq!(fx.spans(v1), vec![(0, 10), (10, 14), (24, 6)], "the next clip gives up what the edge covers");
    assert_eq!(fx.seq.find_item(b).unwrap().1.source_in, f(40), "the trimmed clip keeps its place in its media");
    let next = fx.seq.find_item(c).expect("the next clip is still the same clip").1;
    assert_eq!((next.start, next.source_in), (f(24), f(44)), "it starts later in its media too");
    let d = trim(&mut fx.seq, b, Edge::In, TrimMode::Overwrite, -f(15), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, -f(10), "not before the start of the sequence");
    assert!(fx.seq.find_item(a).is_none(), "a clip covered whole is removed");
    assert_eq!(fx.spans(v1), vec![(0, 24), (24, 6)]);
    let d = trim(&mut fx.seq, b, Edge::Out, TrimMode::Overwrite, -f(4), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, -f(4));
    assert_eq!(fx.spans(v1), vec![(0, 20), (24, 6)], "shorter: a gap, the others stay where they are");
    fx.seq.check().unwrap();
}

/// An overwrite that would leave less than a frame of the clip beside it takes that clip whole: a remnant shorter than
/// a frame could not be trimmed again. Sound, which a trim leaves between frames.
#[test]
fn an_overwrite_trim_leaves_no_clip_shorter_than_a_frame() {
    let mut fx = Fx::new();
    let a1 = fx.a(0);
    let a = fx.put(a1, 0, 10, 40);
    let b = fx.put(a1, 10, 10, 40);
    let mut n = fx.next;
    let half = Tick(f(1).0 / 2);
    let d = trim(&mut fx.seq, b, Edge::In, TrimMode::Overwrite, -(f(10) - half), &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, -(f(10) - half));
    assert!(fx.seq.find_item(a).is_none(), "half a frame of the clip before is no clip");
    let mut n = fx.next;
    trim(&mut fx.seq, b, Edge::In, TrimMode::Overwrite, -half, &mut Fx::ctx(&mut n)).unwrap();
    fx.seq.check().unwrap();
    // the same on the other side
    let c = fx.put(a1, 20, 10, 40);
    let mut n = fx.next;
    let d = trim(&mut fx.seq, b, Edge::Out, TrimMode::Overwrite, f(10) - half, &mut Fx::ctx(&mut n)).unwrap();
    assert_eq!(d, f(10) - half);
    assert!(fx.seq.find_item(c).is_none(), "half a frame of the clip after is no clip");
    fx.seq.check().unwrap();
}

/// Sound cut between frames can be shorter than a frame. With no media before its start and no room there, its In edge
/// has nowhere to go: the limits cross, and the trim leaves it as it is instead of panicking.
#[test]
fn an_in_trim_of_sound_shorter_than_a_frame_with_no_head_moves_nothing() {
    for mode in [TrimMode::Regular, TrimMode::Overwrite, TrimMode::Ripple, TrimMode::InPlace] {
        let mut fx = Fx::new();
        let a1 = fx.a(0);
        let a = fx.put(a1, 0, 10, 0);
        let half = Tick(f(1).0 / 2);
        fx.seq.find_item_mut(a).unwrap().1.duration = half;
        let before = fx.seq.clone();
        for by in [-f(3), f(3)] {
            let mut n = fx.next;
            let d = clamp_trim(&fx.seq, a, Edge::In, mode, by, &Fx::ctx(&mut n)).unwrap();
            assert!(d <= Tick::ZERO, "{mode:?}: it has nothing to give, {d:?}");
        }
        let mut n = fx.next;
        let d = trim(&mut fx.seq, a, Edge::In, mode, f(3), &mut Fx::ctx(&mut n)).unwrap();
        assert_eq!((d, &fx.seq), (Tick::ZERO, &before), "{mode:?}");
    }
}

#[test]
fn a_ripple_of_sound_stopped_between_frames_keeps_later_pictures_on_frames() {
    for grouped in [true, false] {
        let mut fx = Fx::new();
        let (v, a) = (fx.v(0), fx.a(0));
        let sound = fx.put(a, 0, 20, 0);
        let picture = fx.put(v, 20, 10, 0);
        // the sound's media ends 5.4 frames after its Out point
        let tail = Tick(f(1).0 * 54 / 10);
        fx.seq.find_item_mut(sound).unwrap().1.source_in = f(1000) - f(20) - tail;
        let mut n = fx.next;
        let mut ctx = Fx::ctx(&mut n);
        let d = if grouped {
            ripple_trim_group(&mut fx.seq, &[sound], Edge::Out, f(10), &mut ctx).unwrap()
        } else {
            trim(&mut fx.seq, sound, Edge::Out, TrimMode::Ripple, f(10), &mut ctx).unwrap()
        };
        let start = fx.seq.find_item(picture).unwrap().1.start;
        assert_eq!(R.snap(start), start, "grouped={grouped}");
        assert!(d > Tick::ZERO && d <= tail, "grouped={grouped}: {d:?}");
        assert_eq!(start, f(20) + d, "grouped={grouped}");
    }
}

/// A group rate stretch of a linked pair whose sound was trimmed apart gives both one speed, keeps
/// the picture on frames and each clip its media.
#[test]
fn a_group_rate_stretch_gives_a_split_linked_pair_one_speed() {
    for (edge, from_sound) in [(Edge::Out, false), (Edge::Out, true), (Edge::In, false), (Edge::In, true)] {
        let mut fx = Fx::new();
        let (v1, a1) = (fx.v(0), fx.a(0));
        let pic = fx.put(v1, 100, 33, 0);
        let snd = fx.put(a1, 100, 50, 0);
        for clip in [pic, snd] {
            fx.seq.find_item_mut(clip).unwrap().1.link = Some(1);
        }
        let (lead, half) = if from_sound { (snd, 25) } else { (pic, 16) };
        let delta = if edge == Edge::Out { f(-half) } else { f(half) };
        let mut n = fx.next;
        rate_stretch_group(&mut fx.seq, &[pic, snd], lead, edge, delta, &mut Fx::ctx(&mut n)).unwrap();
        let (p, a) = (fx.seq.find_item(pic).unwrap().1.clone(), fx.seq.find_item(snd).unwrap().1.clone());
        let what = format!("{edge:?} from the {}", if from_sound { "sound" } else { "picture" });
        assert!((p.speed - a.speed).abs() < 1e-12, "{what}: picture {} sound {}", p.speed, a.speed);
        assert_eq!((R.snap(p.start), R.snap(p.end())), (p.start, p.end()), "{what}: the picture is on frames");
        for (it, media) in [(&p, f(33)), (&a, f(50))] {
            assert!(it.duration < media, "{what}: stretched shorter");
            assert!((it.duration.0 as f64 * it.speed - media.0 as f64).abs() <= 2.0, "{what}: the media is kept");
        }
        fx.seq.check().unwrap();
    }
}

/// The furthest `delta` a script can send, either way: a block of sounds stops at its limits (one frame, the start of the
/// sequence, the clip before or after it) instead of overflowing, as does a clip stretched alone. Each clip of the block
/// stretches from its own fixed end, so there is room between them.
#[test]
fn a_rate_stretch_takes_the_largest_delta_there_is() {
    for (edge, delta) in [(Edge::Out, i64::MIN), (Edge::Out, i64::MAX), (Edge::In, i64::MIN), (Edge::In, i64::MAX)] {
        for block in [true, false] {
            let mut fx = Fx::new();
            let a1 = fx.a(0);
            let first = fx.put(a1, 10, 24, 0);
            let second = fx.put(a1, 50, 24, 0);
            fx.put(a1, 90, 24, 0);
            let lead = if edge == Edge::Out { second } else { first };
            let mut n = fx.next;
            let ctx = &mut Fx::ctx(&mut n);
            if block {
                rate_stretch_group(&mut fx.seq, &[first, second], lead, edge, Tick(delta), ctx).unwrap();
            } else {
                rate_stretch_items(&mut fx.seq, &[lead], edge, Tick(delta), ctx).unwrap();
            }
            fx.seq.check().unwrap();
            let grows = (edge == Edge::Out) == (delta > 0);
            let (_, it) = fx.seq.find_item(lead).unwrap();
            assert_eq!(it.duration > f(24), grows, "{edge:?} by {delta}, block {block}: {:?}", it.duration);
            assert!(it.start >= Tick::ZERO && it.end() <= f(90), "{edge:?} by {delta}, block {block}: {:?} to {:?}", it.start, it.end());
        }
    }
}
