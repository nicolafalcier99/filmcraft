//! Settings ▸ Media ▸ Automatically refresh growing files: media files that change on disk while
//! the project is open are read again, whether they are still being written (a recording, an
//! ingest) or were replaced (a render from EffectCraft or After Effects written over the file a
//! clip uses).
//!
//! Each file media item's file is compared by size and modification time with what it was when
//! last seen. The desktop app takes the stamps every *Refresh growing files every* seconds and as
//! soon as its window comes back to the front, on a worker thread so a file on a slow network share
//! never holds up the interface ([`Session::start_media_scan`], [`Session::poll_media_scan`]); the
//! worker also lists the files, which in a project of thousands of clips is a few milliseconds the
//! interface would otherwise spend on it. `media.refreshChanged` takes them on the spot (CLI,
//! agents).
//!
//! Refreshing opens the file again, as the media pool opens the item (an image sequence through
//! the sequence opener, at its rate): the item gets the file's new [`MediaInfo`] (a longer
//! duration, another frame size), the record of what that open read (the item's record of its
//! original, [`MediaClip::last_read`]: the file, its stamp and its identity, so a proxy made from
//! the file before is stale, [`MediaClip::proxy_is_stale`]), whose identity, taken from the file
//! that open held and not from a second look at its path, relinking compares against; the media pool swaps in the new
//! source (the old one still indexes the file as it was), and the view is refreshed without an
//! undo step or modifying a clean project ([`Session::bump_view`]): the file changed, not the edit. A
//! start timecode set with Modify Timecode is an edit, and stays.
//!
//! Each look compares a path's file with the stamp the last look saw, and with what each item on
//! the path records of the file the path's latest read names (an import, a link, the record a
//! project was saved with, where the path still reaches that file): a file changed since an item
//! read it is read again, at the first look too, and though a read made for another item came after
//! the change. A path with no read yet is only remembered at its first look. A file that can't be
//! opened (still being written, or not media FilmCraft reads) keeps its new stamp, and is tried
//! again only once its stamp changes again, not on every look: a file that becomes readable
//! without a new size or modification time is read again only by a relink, or, for an item with a
//! proxy, by the project opened again. Meanwhile each item on it records the stamp it was seen with
//! and no identity, so a proxy made from the file before is stale, and the pool lets go of the
//! source opened from the file before, so the item shows the slate rather than the old file.
//!
//! Every read of a file is also kept by the path its items name ([`Seen::read`]), as the latest
//! read there. Every item naming the path takes a read of the watcher's at once, a read anew of a
//! project opened or of files that came back once it lands ([`Session::read_anew`],
//! [`Session::land_reads`]: the newest read asked for there, or a proxy job's own copy of the same
//! file made since), and any read at a history change ([`Session::take_latest_reads`]); an item
//! whose record changes so lets go of the source opened under the old one.
//!
//! The file of media made offline is not looked at, but it keeps the stamp it was last seen with
//! for as long as an item uses it, and a change found while only made-offline media uses the file
//! is not taken as seen: nothing could read it, so it is still owed when the media comes back (an
//! undo of Make Offline), also when the media went offline or came back while a look ran.
//!
//! A Craft Link file (`.craftlink`, a composition of an EffectCraft project as media) is a few
//! lines that stay as they are while the project they name is saved. Its stamp is the link file's
//! with the project's folded in ([`stamp`], `filmcraft_link::watch::combined_stamp`), in every look
//! and in every record a look or a read anew leaves ([`as_seen`]), so a save of the project is a
//! change of the item's file like any other: the link is opened again, the item takes the
//! composition's new details, and the view is refreshed. A look on a worker thread opens the
//! changed link there ([`open_links`]), since the other application's helper may be busy for a long
//! while; the interface's thread only puts the source in the pool. An import records the folded
//! stamp too ([`MediaPool::open_file_recorded`]), so the look after it finds nothing new.
//!
//! [`MediaInfo`]: filmcraft_media::MediaInfo
//! [`MediaClip::last_read`]: filmcraft_project::MediaClip::last_read
//! [`MediaClip::proxy_is_stale`]: filmcraft_project::MediaClip::proxy_is_stale

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use filmcraft_media::{MediaError, MediaInfo, SharedSource};
use filmcraft_project::{FileRecord, ItemId, ItemKind, MediaIdentity, MediaRef, Project};
use serde_json::{Value, json};

use crate::clip_ops::{FILE_TC, file_timecode, timecode_entry};
use crate::media_pool::{Identify, OfflineChange};
use crate::{MediaPool, Result, Services, Session};

/// A file's size and modification time.
pub type Stamp = filmcraft_project::FileStamp;

/// What FilmCraft last saw of a media file, by the path its items name ([`Session::media_stamps`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// The stamp the watcher last took as seen (a change only made-offline media could read is
    /// not), kept while an item names the path: a change is told from it.
    pub stamp: Option<Stamp>,
    /// The latest read of the file at the path, whole: every read of an item's file puts its
    /// record here as well as in the item. Kept while the project is open, whether or not an item
    /// names the path now, as its history can bring back any path.
    pub read: Option<FileRecord>,
}

/// What a look at the project's media files took on a worker thread, once it is over.
pub type MediaScan = Arc<Mutex<Option<Look>>>;

/// A finished look ([`MediaScan`]).
pub struct Look {
    /// The path of each file looked at, as its items name it, with its stamp.
    stamps: Vec<(String, Option<Stamp>)>,
    /// The changed Craft Link files, opened by the worker ([`open_links`]).
    links: LinkOpens,
}

/// Per item on a changed Craft Link file, the path it named when the look began and what opening it
/// gave.
type LinkOpens = HashMap<ItemId, (String, std::result::Result<(SharedSource, FileRecord), MediaError>)>;

/// The stamp of the file at `path`, where it is there and the host keeps times ([`look`]).
pub(crate) fn stamp(services: &dyn Services, path: &str) -> Option<Stamp> {
    look(services, path).ok().flatten()
}

/// A look at the file at `path`, as every look takes it: an error when it is missing, `None` where
/// the host keeps no times ([`Services::file_stamp`]). A Craft Link file's is [`link_stamp`]'s.
fn look(services: &dyn Services, path: &str) -> std::io::Result<Option<Stamp>> {
    match link_stamp(path) {
        Some(link) => Ok(Some(link)),
        None => services.file_stamp(path),
    }
}

/// The stamp a look takes of a Craft Link file. Such a file never changes while the project it names
/// is saved again and again: its stamp is taken with that project's folded in, so every look sees a
/// save there as a change of the item's file. None for any other file, and for a link file that
/// isn't there.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn link_stamp(path: &str) -> Option<Stamp> {
    filmcraft_link::watch::combined_stamp(Path::new(path)).map(|(size, modified)| Stamp::new(size, modified))
}

/// The web build starts no other application: it has no Craft Link file to stamp.
#[cfg(target_arch = "wasm32")]
pub(crate) fn link_stamp(_: &str) -> Option<Stamp> {
    None
}

/// `read`, a read of `file`, as the watcher keeps it: a read of a Craft Link file with the stamp
/// the watcher's look took of it (`seen`, [`stamp`]: the link file's with its project's folded in)
/// in place of the link file's own, which the open recorded. Each look compares its stamp with the
/// records of the items on the path, so a record of the link file's own stamp would read as a file
/// changed since at every look, and the link would be opened again every few seconds. Any other
/// file's read is left as it is.
fn as_seen(mut read: FileRecord, file: &str, seen: Option<Stamp>) -> FileRecord {
    if seen.is_some() && filmcraft_link::watch::is_link_file(Path::new(file)) {
        read.stamp = seen;
    }
    read
}

/// A file a proxy's record needs read anew ([`due_reads`]): the path its items name, the file the
/// pool opens there, and the record its stat alone gives, with no identity, which the path's items
/// keep until the read lands.
#[derive(Clone, Debug)]
pub(crate) struct Due {
    path: String,
    file: String,
    stat: FileRecord,
}

/// The reads anew asked for ([`Session::read_anew`]) and not landed yet.
#[derive(Default)]
pub(crate) struct PendingReads {
    /// How many reads anew have been asked for: one asked for later has a higher number, and is
    /// the newer read. A media job's thread reads this count as its copy opens, so a proxy job's
    /// copy counts as a read made then ([`crate::proxies::JobOutput::reads_opened`]).
    pub(crate) asked: Arc<AtomicU64>,
    /// Each path whose items hold a record no whole read has replaced yet: the stat it was asked
    /// with, and what the items record meanwhile ([`Session::land_reads`]).
    awaited: HashMap<String, Awaited>,
    /// The jobs making the reads, whose reads land once they finish ([`Session::poll_reads`]).
    jobs: Vec<ReadJob>,
}

impl PendingReads {
    /// Whether no job's reads are still to land.
    pub(crate) fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Whether the read asked for last at `path` is still on its way: its job is still queued.
    /// Until it lands, what the path's items record is provisional: a proxy job's copy may stand
    /// in for that read, which can still tell of a newer file at the very size and time the copy
    /// found. Once its job is gone (the read landed, told nothing, or was the project before's,
    /// whose job [`Session::poll_reads`] drops), no read can replace what the path's items hold,
    /// so it is settled.
    pub(crate) fn awaits(&self, path: &str) -> bool {
        self.awaited.get(path).is_some_and(|a| self.jobs.iter().any(|job| job.asked == a.asked))
    }
}

/// What a path awaits: the read asked for last there, by its number, the record the stat it was
/// asked with gave, and what the path's items record while it awaits, that stat's record or a
/// proxy job's own copy of the file that landed first ([`Session::land_reads`]).
/// A new request takes the path over: its stat is the awaited one, whatever landed under the old.
struct Awaited {
    asked: u64,
    stat: FileRecord,
    record: FileRecord,
}

/// How a whole read of a file came to be made, which decides whether it lands
/// ([`Session::land_reads`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Made {
    /// By the job reading anew with this number.
    Asked(u64),
    /// By a proxy job's own copy of the file, opened once this many reads anew had been asked
    /// for.
    Since(u64),
}

/// What a whole read coming in does at a path that awaits one ([`Session::land_reads`]).
enum Landing {
    /// Lands nowhere and the path awaits on: an older read, one that tells no more than the
    /// stat, or a copy of what the path records already.
    Nowhere,
    /// A proxy job's copy standing in for the awaited read until it comes: the items record it,
    /// and the path goes on awaiting the read asked for last there, which may tell of a newer
    /// file than any the copy opened.
    Copy,
    /// The read asked for last at the path, and not what the items record yet: they take it, and
    /// the path awaits no read after it. Taken also where its order against a copy that landed
    /// first can't be known, the copy's stamp and its own being the stat's: of two outcomes
    /// whose order is unknown, the one that leaves a proxy stale mends itself on the next look,
    /// the one that leaves it wrongly current doesn't.
    Read,
    /// The read asked for last at the path, which the items record already: the wait ends, and
    /// nothing changes.
    Recorded,
}

impl Awaited {
    /// How `read`, a whole read of the file made as `made` says, bears on what this path awaits:
    /// it tells more than the stat, and is the read asked for last ([`Made::Asked`]), or a read
    /// of the stat's file at its stamp made since that was asked for ([`Made::Since`]: a proxy
    /// job's copy opened after the stat). A read asked for before, or made before, is older than
    /// the stat and never lands, whatever it read. One that couldn't read the file tells no more
    /// than the stat, so the path still awaits a read, which a proxy job's copy made once the
    /// file opens can be.
    fn landing(&self, read: &FileRecord, made: Made) -> Landing {
        if *read == self.stat {
            return Landing::Nowhere;
        }
        match made {
            Made::Asked(n) if n != self.asked => Landing::Nowhere,
            Made::Asked(..) => {
                if *read == self.record {
                    Landing::Recorded
                } else {
                    Landing::Read
                }
            }
            Made::Since(n) if n >= self.asked && read.file == self.stat.file && read.stamp == self.stat.stamp => {
                if *read == self.record {
                    Landing::Nowhere
                } else {
                    Landing::Copy
                }
            }
            Made::Since(..) => Landing::Nowhere,
        }
    }
}

/// A job reading anew the files of a project opened, or of files that came back after they were
/// missing ([`Session::read_anew`]), and its reads once it finishes ([`Session::poll_reads`]).
struct ReadJob {
    job: u64,
    /// `Session::document_epoch` when the job started: another project's paths are not these.
    epoch: u64,
    /// The number its reads were asked for by ([`PendingReads::asked`]).
    asked: u64,
    reads: Arc<Mutex<Vec<(Due, FileRecord)>>>,
}

/// The reads anew that `items`' records need where the pool opens their files anew without the
/// watcher: those of items with a proxy made from a recorded file (file media not made offline)
/// whose record may no longer describe the file their path reaches now (another file, another
/// stamp, or no identity), and those whose path still awaits a read ([`PendingReads::awaits`]:
/// what its items record may be a proxy job's copy standing in for the awaited read, and another
/// file may have come to the path since that copy opened), each path once, from a stat of each
/// file and nothing read. Nothing compares the record of an item without such a proxy before the
/// watcher's next look, which compares its file with it, so it is left as recorded, at no read:
/// opening a project of thousands of clips reads only what its proxies need. A file that isn't
/// there is due no read. On a host without stamps (the browser) a stat can't show a file
/// unchanged, so every such item's file is due one.
fn due_reads(p: &Project, pool: &MediaPool, services: &dyn Services, items: &[ItemId], pending: &PendingReads) -> Vec<Due> {
    let mut due: BTreeMap<String, Due> = BTreeMap::new();
    for &item in items {
        let Some(m) = p.item(item).and_then(|it| it.as_media()).filter(|m| !m.offline && m.proxy_made_from.is_some()) else { continue };
        let MediaRef::File { path } = &m.media else { continue };
        if due.contains_key(path) {
            continue;
        }
        let Ok(file) = pool.follow(path) else { continue };
        let Ok(now) = look(services, &file) else { continue };
        let spelled = crate::doc_path::spelled_out(&file);
        // A record that matches the file to the look, identity and all, is a settled one and no
        // read is due; an awaited path's record is settled by nothing until the read lands.
        if now.is_some() && !pending.awaits(path) && m.last_read.as_ref().is_some_and(|r| r.file == spelled && r.stamp == now && r.identity.is_some()) {
            continue;
        }
        due.insert(path.clone(), Due { path: path.clone(), file, stat: FileRecord { file: spelled, stamp: now, identity: None } });
    }
    due.into_values().collect()
}

/// Read each of `due`'s files whole, once however many paths reach it, through one open
/// ([`crate::media_pool::read_record`]); one that won't open keeps the record its stat gave. Stops
/// at a cancel, with the reads made until then.
fn read_due(due: Vec<Due>, services: &dyn Services, progress: &filmcraft_export::Progress) -> Vec<(Due, FileRecord)> {
    let mut read: HashMap<String, FileRecord> = HashMap::new();
    let mut reads = Vec::new();
    for d in due {
        if progress.cancel.load(Ordering::Relaxed) {
            break;
        }
        let record = read
            .entry(d.stat.file.clone())
            .or_insert_with(|| {
                crate::media_pool::read_record(&d.file, services, Identify::IfReadable)
                    .map_or_else(|_| d.stat.clone(), |opened| as_seen(opened, &d.file, d.stat.stamp))
            })
            .clone();
        progress.done.fetch_add(1, Ordering::Relaxed);
        reads.push((d, record));
    }
    reads
}

/// The files of `p`'s file media items (made-offline ones aside): each item's path → the file the
/// media pool opens for it. Paths the pool does not follow ([`MediaPool::follow`]) are left out.
pub fn media_files(p: &Project, pool: &MediaPool) -> BTreeMap<String, String> {
    p.items
        .values()
        .filter_map(|i| match &i.kind {
            ItemKind::Media(m) if !m.offline => match &m.media {
                MediaRef::File { path } => Some((path.clone(), pool.follow(path).ok()?)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Whether `p` has a file media item to watch (made-offline ones aside): the interface's check on
/// every frame, which stops at the first one ([`media_files`] lists them all).
pub fn has_media_files(p: &Project) -> bool {
    p.items.values().any(|i| matches!(&i.kind, ItemKind::Media(m) if !m.offline && matches!(m.media, MediaRef::File { .. })))
}

/// Whether `p` has a Craft Link item to watch (made-offline ones aside): a media item whose file is
/// named as a link file. The interface's check before a look at the link files alone
/// ([`Session::start_link_scan`]).
pub fn has_link_files(p: &Project) -> bool {
    p.items.values().any(|i| match &i.kind {
        ItemKind::Media(m) if !m.offline => match &m.media {
            MediaRef::File { path } => filmcraft_link::watch::is_link_file(Path::new(path)),
            _ => false,
        },
        _ => false,
    })
}

/// On a look's worker thread, before its stamps reach the interface: open each Craft Link file the
/// look's result will have read again, as the media pool opens its items. The open asks the other
/// application's helper, which answers one request at a time and may be a long while at a frame: the
/// interface's thread ([`Session::poll_media_scan`]) only puts the sources opened here in the pool.
/// `looked` is each item path of the look, the file the pool opens there and its stamp now;
/// `last_seen` is what was seen of the link files when the look began. A link file is told as
/// changed as [`Session::apply_media_stamps`] tells it: its stamp moved since the last look, or an
/// item on it records the file the latest read at the path names at another stamp, and media not
/// made offline is there to read it. So one that would not open, which keeps the stamp it was seen
/// with, is not asked for again at every look.
fn open_links(
    p: &Project,
    pool: &MediaPool,
    services: &dyn Services,
    last_seen: &HashMap<String, Seen>,
    looked: &[(String, String, Option<Stamp>)],
) -> LinkOpens {
    let mut opened = LinkOpens::new();
    for (path, file, now) in looked {
        let (Some(now), Some(seen)) = (now, last_seen.get(path)) else { continue };
        if !filmcraft_link::watch::is_link_file(Path::new(file)) {
            continue;
        }
        // each item on the path (made-offline ones aside), with what it records of its file
        let items: Vec<_> = p.items.iter().filter_map(|(id, it)| it.as_media().filter(|m| reads_path(m, path)).map(|m| (*id, it.name.as_str(), m))).collect();
        let moved = !items.is_empty() && seen.stamp.is_some_and(|last| last != *now);
        let behind = seen.read.as_ref().is_some_and(|latest| {
            items.iter().filter_map(|(_, _, m)| m.last_read.as_ref()).any(|r| r.file == latest.file && r.stamp.is_some_and(|s| s != *now))
        });
        if moved || behind {
            for (id, name, m) in items {
                opened.insert(id, (path.clone(), pool.open_recorded(m, file, name, services, Identify::IfReadable)));
            }
        }
    }
    opened
}

/// Whether `m` reads the file at `path`: it names the path, and is not made offline.
fn reads_path(m: &filmcraft_project::MediaClip, path: &str) -> bool {
    !m.offline && matches!(&m.media, MediaRef::File { path: named } if named == path)
}

/// `media.refreshChanged`: stamp the project's media files now and read the changed ones again.
pub(crate) fn refresh_changed(s: &mut Session, _: &Value) -> Result<Value> {
    let now = media_files(&s.project, &s.media).into_iter().map(|(p, file)| (p, stamp(&*s.services, &file))).collect();
    // a command that waits: the changed files, links among them, are opened here
    s.apply_media_stamps(now, None)
}

/// Gives `item` what a read of its file found beside its record: the `info`, the `identity` where the read could take one,
/// and the name of a composition renamed in EffectCraft, which the item and its clips follow unless the user named them.
/// A start timecode set with Modify Timecode stays: the file's goes where Reset finds it ([`FILE_TC`]).
/// Whether it renamed the item.
pub(crate) fn take_facts(p: &mut Project, item: ItemId, mut info: MediaInfo, identity: Option<MediaIdentity>) -> bool {
    let Some(it) = p.item_mut(item) else { return false };
    let set_by_hand = it.metadata.get_mut(FILE_TC).map(|file| *file = timecode_entry(info.start_timecode)).is_some();
    let Some(m) = it.as_media_mut() else { return false };
    if set_by_hand {
        info.start_timecode = m.info.start_timecode;
    }
    let was = std::mem::replace(&mut m.info, info);
    if identity.is_some() {
        m.identity = identity;
    }
    let (MediaRef::File { path }, now) = (m.media.clone(), m.info.name.clone()) else { return false };
    let Some(name) = crate::craft_link::renamed(&it.name, &path, &was.name, &now) else { return false };
    let old = std::mem::replace(&mut it.name, name.clone());
    crate::craft_link::rename_clips(p, item, &old, &name);
    true
}

impl Session {
    /// Start stamping the project's media files on a worker thread, unless a look is still
    /// running (or the build has no files to look at: the web app).
    pub fn start_media_scan(&mut self) {
        self.start_scan(false);
    }

    /// [`Self::start_media_scan`] for the project's Craft Link files alone ([`has_link_files`]): a
    /// look at a few small files, light enough to take every second or two, so a save in the other
    /// application shows while both windows are in view. Its result is applied as any look's is
    /// ([`Self::poll_media_scan`]); the files it leaves out keep what was last seen of them.
    pub fn start_link_scan(&mut self) {
        self.start_scan(true);
    }

    fn start_scan(&mut self, links_only: bool) {
        let nothing_to_watch = if links_only { !has_link_files(&self.project) } else { !has_media_files(&self.project) };
        if self.media_scan.is_some() || cfg!(target_arch = "wasm32") || nothing_to_watch {
            return;
        }
        let (project, pool, services) = (self.project.clone(), self.media.clone(), self.services.clone());
        // what was last seen of the link files: the worker tells a changed one by it ([`open_links`])
        let links = self.media_stamps.iter().filter(|(path, _)| filmcraft_link::watch::is_link_file(Path::new(path.as_str())));
        let last_seen: HashMap<String, Seen> = links.map(|(path, seen)| (path.clone(), seen.clone())).collect();
        let slot: MediaScan = Arc::default();
        let out = slot.clone();
        let spawned = std::thread::Builder::new().name("media-watch".into()).spawn(move || {
            let files = media_files(&project, &pool).into_iter().filter(|(_, file)| !links_only || filmcraft_link::watch::is_link_file(Path::new(file)));
            let looked: Vec<(String, String, Option<Stamp>)> = files
                .map(|(p, file)| {
                    let now = stamp(&*services, &file);
                    (p, file, now)
                })
                .collect();
            // here and not on the interface's thread: an open of a link waits for the other application
            let links = open_links(&project, &pool, &*services, &last_seen, &looked);
            let stamps = looked.into_iter().map(|(p, _, now)| (p, now)).collect();
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(Look { stamps, links });
        });
        if spawned.is_ok() {
            self.media_scan = Some(slot);
        }
    }

    /// Apply a finished look (`None` while there is none, or it is still running).
    pub fn poll_media_scan(&mut self) -> Option<Result<Value>> {
        let look = self.media_scan.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner).take()?;
        self.media_scan = None;
        Some(self.apply_media_stamps(look.stamps, Some(look.links)))
    }

    /// Compare the media files' stamps with the ones last seen and read the changed files
    /// again. Returns `{refreshed: [item ids]}`.
    ///
    /// The stamps are of the files the project used when the look began, and the project may have
    /// changed since: media made offline, or brought back by an undo. A changed file's stamp moves
    /// to the new one only when media not made offline is there to read the change, and every file
    /// an item still uses keeps a stamp: a change no item read is never recorded as seen, or the
    /// media that comes back would keep the old file's details (its length, its picture size).
    ///
    /// `links`, of a look taken on a worker thread, holds the changed Craft Link files it opened:
    /// no link is opened here then. A change of one it opened for no item still on the path is left
    /// for the next look. `None` opens every changed file here.
    fn apply_media_stamps(&mut self, now: Vec<(String, Option<Stamp>)>, mut links: Option<LinkOpens>) -> Result<Value> {
        // Only the files the project uses now keep their stamps; every read is kept.
        let mut before: HashMap<String, Seen> = std::mem::take(&mut self.media_stamps);
        // Each file the project's media uses now, and whether any media on it is not made offline.
        let mut used: HashMap<&str, bool> = HashMap::new();
        // What each item on a path records of its file: a read made for one item (an import, a
        // link) is the latest at the path, but another item on the file still records its own.
        let mut recorded: HashMap<&str, Vec<&FileRecord>> = HashMap::new();
        for m in self.project.items.values().filter_map(|it| it.as_media()) {
            if let MediaRef::File { path } = &m.media {
                *used.entry(path.as_str()).or_default() |= !m.offline;
                if !m.offline
                    && let Some(read) = &m.last_read
                {
                    recorded.entry(path.as_str()).or_default().push(read);
                }
            }
        }
        let mut changed = BTreeMap::new();
        for (path, stamp) in now {
            let mut seen = before.remove(&path).unwrap_or_default();
            match (seen.stamp, stamp) {
                // Not there right now (an app saving by delete and rename): keep the last stamp.
                (_, None) => {}
                // Changed, but all the media on it was made offline since the look began: nothing
                // reads the change now, so the last stamp stays and the change is owed to the media
                // that comes back. Media still online on the file reads it below and the stamp
                // moves, or that media would read the file again on every look.
                (Some(last), Some(new)) if last != new && used.get(path.as_str()) == Some(&false) => {}
                (last, Some(new)) => {
                    // An item that records the file the latest read at the path names, at another
                    // stamp than the file has now, read a file changed since: it is read again,
                    // with no stamp seen before (the first look, or a path no item named while it
                    // was written over), and though a read made for another item came after the
                    // change. The item a read was made for records it, and a history change gives
                    // every item the latest read at its path. A record of another file (a moved
                    // project's) isn't compared, so such a path's first look only remembers it.
                    let behind = seen.read.as_ref().is_some_and(|latest| {
                        recorded.get(path.as_str()).is_some_and(|reads| reads.iter().any(|r| r.file == latest.file && r.stamp.is_some_and(|s| s != new)))
                    });
                    let moved = behind || last.is_some_and(|l| l != new);
                    // a changed link the worker opened for no item still on the path: not seen yet
                    let unopened = moved
                        && filmcraft_link::watch::is_link_file(Path::new(&path))
                        && links.as_ref().is_some_and(|opened| {
                            !opened
                                .iter()
                                .any(|(id, (at, _))| *at == path && self.project.item(*id).and_then(|it| it.as_media()).is_some_and(|m| reads_path(m, at)))
                        });
                    if !unopened {
                        if moved {
                            changed.insert(path.clone(), new);
                        }
                        seen.stamp = Some(new);
                    }
                }
            }
            if seen != Seen::default() {
                self.media_stamps.insert(path, seen);
            }
        }
        // A file the look did not take keeps its last stamp while an item uses it: its media was
        // offline when the look began, and may still be, or be back by an undo. Seen for the first
        // time by the next look, a change made meanwhile would only be remembered, and never read.
        // A path no item uses keeps only its read.
        for (path, seen) in before {
            let seen = if used.contains_key(path.as_str()) { seen } else { Seen { stamp: None, read: seen.read } };
            if seen != Seen::default() {
                self.media_stamps.insert(path, seen);
            }
        }
        if changed.is_empty() {
            return Ok(json!({"refreshed": []}));
        }
        let mut fresh = Vec::new();
        // the read of each changed path: the record of an open that passed as media, or, for a
        // file that won't open, the stamp it was seen with and no identity
        let mut reads: BTreeMap<String, FileRecord> = BTreeMap::new();
        let mut failed = BTreeSet::new();
        for (id, it) in &self.project.items {
            let Some(m) = it.as_media().filter(|m| !m.offline) else { continue };
            let MediaRef::File { path } = &m.media else { continue };
            let Some(stamp) = changed.get(path) else { continue };
            if failed.contains(path) {
                continue;
            }
            let Ok(file) = self.media.follow(path) else { continue };
            // Opened as the pool opens the item (a sequence as a sequence, at its rate), so the
            // info is what a new import would get, and the record is what that open read.
            let open = match links.as_mut() {
                Some(opened) if filmcraft_link::watch::is_link_file(Path::new(&file)) => {
                    // an item that came to the path since the look began takes the read below, and opens it itself
                    let Some((_, open)) = opened.remove(id).filter(|(at, _)| at == path) else { continue };
                    open
                }
                _ => self.media.open_recorded(m, &file, &it.name, &*self.services, Identify::IfReadable),
            };
            match open {
                Ok((src, record)) => {
                    let record = as_seen(record, &file, Some(*stamp));
                    let mut info = src.info().clone();
                    if info.kind == filmcraft_media::MediaKind::Still
                        && let Some(v) = info.video.as_mut()
                    {
                        v.frame_rate = crate::settings::timebase_rate(&self.prefs.media.indeterminate_timebase);
                    }
                    reads.insert(path.clone(), record.clone());
                    fresh.push((*id, path.clone(), info, record, src));
                }
                Err(_) => {
                    failed.insert(path.clone());
                    reads.insert(path.clone(), FileRecord { file: crate::doc_path::spelled_out(&file), stamp: Some(*stamp), identity: None });
                }
            }
        }
        if reads.is_empty() {
            return Ok(json!({"refreshed": []}));
        }
        let p = Arc::make_mut(&mut self.project);
        let mut refreshed: Vec<ItemId> = Vec::new();
        let mut renamed = false;
        for (id, path, info, record, src) in fresh {
            // the identity is from the open above: a file renamed over the path since must not become the one Make Offline may delete (#5863)
            renamed |= take_facts(p, id, info, record.identity);
            if let Some(m) = p.item_mut(id).and_then(|it| it.as_media_mut()) {
                m.last_read = Some(record);
                self.media.insert_reopened_file(id, &path, src, m.interpret.raw);
                *self.media_revisions.entry(id).or_default() += 1;
                refreshed.push(id);
            }
        }
        // Every other item at a path read takes its read. One whose file won't open lets go of
        // the source opened from the file before, so it shows the file as it is (the slate, until
        // it opens) rather than the old file through a source still holding it, and a proxy made
        // from that file is stale. Its identity is kept: Make Offline trusts it as the file the
        // project imported or linked.
        self.give_reads(reads);
        if renamed {
            // a name that is seen and saved: the project changed
            self.bump();
        }
        self.bump_view();
        Ok(json!({"refreshed": refreshed.iter().map(|i| i.0).collect::<Vec<_>>()}))
    }

    /// Read anew, on a background job, the files of `items` whose records a proxy needs read
    /// again, where the pool opens them anew without the watcher: a project opened, files that
    /// came back after they were missing ([`due_reads`]). Nothing is read here. Until a whole read
    /// of a file lands ([`Self::land_reads`]), every item on its path records what a stat of it
    /// tells, with no identity, so a proxy made from the file proves nothing yet and the original
    /// plays. A path read anew again awaits only the newer read. Not an edit; the items'
    /// identities, which relinking checks against, are left as import or a link recorded them.
    pub(crate) fn read_anew(&mut self, items: &[ItemId]) {
        let due = due_reads(&self.project, &self.media, &*self.services, items, &self.pending_reads);
        if due.is_empty() {
            return;
        }
        self.give_reads(due.iter().map(|d| (d.path.clone(), d.stat.clone())).collect::<Vec<_>>());
        // released after the stats above: a job's copy that sees this number (acquired before it
        // opens) opens after them
        let asked = self.pending_reads.asked.fetch_add(1, Ordering::Release) + 1;
        for d in &due {
            self.pending_reads.awaited.insert(d.path.clone(), Awaited { asked, stat: d.stat.clone(), record: d.stat.clone() });
        }
        let id = self.next_job_id();
        let job = crate::Job::new(id, "Checking proxies are up to date".into(), crate::JobKind::Other);
        job.progress.total.store(due.len() as u64, Ordering::Relaxed);
        let (prog, res, services) = (job.progress.clone(), job.result.clone(), self.services.clone());
        let reads: Arc<Mutex<Vec<(Due, FileRecord)>>> = Arc::default();
        let out = reads.clone();
        let run = move || {
            let t0 = web_time::Instant::now();
            let read = read_due(due, &*services, &prog);
            *out.lock().unwrap_or_else(PoisonError::into_inner) = read;
            let secs = t0.elapsed().as_secs_f64();
            let report = if prog.cancel.load(Ordering::Relaxed) {
                Err("cancelled".to_string())
            } else {
                *prog.status.lock().unwrap_or_else(PoisonError::into_inner) = format!("Done in {secs:.1}s");
                Ok(filmcraft_export::Report { frames: prog.done.load(Ordering::Relaxed), seconds: secs, ..Default::default() })
            };
            prog.finished.store(true, Ordering::Relaxed);
            *res.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
        };
        let run = crate::export_tools::guard_job(job.progress.clone(), job.result.clone(), run);
        self.jobs.push(job);
        self.pending_reads.jobs.push(ReadJob { job: id, epoch: self.document_epoch, asked, reads });
        if cfg!(target_arch = "wasm32") {
            run();
        } else {
            // a thread that can't start fails the job, saying why; the items keep the records
            // their stats gave, so their proxies prove nothing and the originals play
            let _ = crate::export_tools::spawn_job(self, id, "filmcraft-read-anew", run);
        }
    }

    /// Land the reads of finished [`Self::read_anew`] jobs ([`Self::land_reads`]). The reads of a
    /// project opened before land nowhere. Called with the other jobs' results
    /// ([`Session::poll_persistence`]) and before each command (headless sessions).
    pub(crate) fn poll_reads(&mut self) {
        for pending in std::mem::take(&mut self.pending_reads.jobs) {
            let job = self.jobs.iter().find(|j| j.id == pending.job);
            if pending.epoch != self.document_epoch {
                if let Some(j) = job {
                    j.progress.cancel.store(true, Ordering::Relaxed);
                }
            } else if job.is_none_or(|j| j.progress.finished.load(Ordering::Relaxed)) {
                let reads = std::mem::take(&mut *pending.reads.lock().unwrap_or_else(PoisonError::into_inner));
                self.land_reads(reads.into_iter().map(|(due, read)| (due.path, read, Made::Asked(pending.asked))).collect());
            } else {
                self.pending_reads.jobs.push(pending);
            }
        }
    }

    /// Land `reads`, whole reads of the files at their paths, each made as it says, at the paths
    /// that await one ([`Awaited::landing`]). A read asked for last at its path lands as the
    /// latest read at the path, where the record awaited is still that, and as the record of each
    /// item on the path still recording what was awaited there — the stat's, or a proxy job's own
    /// copy of the file the stat names, at its stamp, opened since, which lands in its place and
    /// keeps the path awaiting until the read asked for last comes. That read lands too where it
    /// differs, even when a copy landed first and its order against the copy can't be known: a
    /// proxy left stale by mistake is read again, one left current for a file FilmCraft hasn't
    /// read is not. Each landed read lets go of the source opened under the record it replaces, as
    /// the watcher's reads do ([`Self::give_reads`]). An older read lands nowhere, and so does any
    /// read where a read made since (the watcher's, an import's, a link's) took the record
    /// awaited.
    pub(crate) fn land_reads(&mut self, reads: Vec<(String, FileRecord, Made)>) {
        // each path's landed read, with the record of its file it replaces
        let mut landed: HashMap<String, (FileRecord, FileRecord)> = HashMap::new();
        for (path, read, made) in reads {
            let Entry::Occupied(mut awaited) = self.pending_reads.awaited.entry(path) else { continue };
            let record = awaited.get().record.clone();
            let (path, takes) = match awaited.get().landing(&read, made) {
                Landing::Nowhere => continue,
                // the items hold the copy now; the read asked for last there may tell of a file
                // the copy's open didn't reach, and still has to come
                Landing::Copy => {
                    awaited.get_mut().record = read.clone();
                    (awaited.key().clone(), true)
                }
                Landing::Read => (awaited.remove_entry().0, true),
                Landing::Recorded => (awaited.remove_entry().0, false),
            };
            if !takes {
                continue;
            }
            if let Some(seen) = self.media_stamps.get_mut(&path)
                && seen.read.as_ref() == Some(&record)
            {
                seen.read = Some(read.clone());
            }
            // the items match against the record they held before this batch: where a path lands
            // twice in it (one job's copies of two items on the path), the later read replaces that
            match landed.entry(path) {
                Entry::Occupied(mut l) => l.get_mut().1 = read,
                Entry::Vacant(v) => {
                    v.insert((record, read));
                }
            }
        }
        if landed.is_empty() {
            return;
        }
        let newer: Vec<(ItemId, FileRecord)> = self
            .project
            .items
            .values()
            .filter_map(|it| {
                let m = it.as_media()?;
                let MediaRef::File { path } = &m.media else { return None };
                let (record, read) = landed.get(path)?;
                (m.last_read.as_ref() == Some(record)).then(|| (it.id, read.clone()))
            })
            .collect();
        self.take_records(newer);
        self.bump_view();
    }

    /// Keep the records of `items`' originals as the latest reads at the paths they name
    /// ([`Self::keep_reads`]).
    pub(crate) fn note_reads(&mut self, items: &[ItemId]) {
        let reads: Vec<(String, FileRecord)> = items
            .iter()
            .filter_map(|id| {
                let m = self.project.item(*id)?.as_media()?;
                let MediaRef::File { path } = &m.media else { return None };
                Some((path.clone(), m.last_read.clone()?))
            })
            .collect();
        self.keep_reads(reads);
    }

    /// Keep what the project saved of `items`' files as the last reads of them
    /// ([`Self::note_reads`]) where an item's path still reaches the file its record names, or no
    /// file (one missing at the open is compared with it once it is back). A path that reaches
    /// another file (a project opened from another folder, its files copied there) has no read of
    /// that file yet, so the watcher's first look at it only remembers it, and a project whose
    /// copies didn't keep their times isn't read whole there. A path the pool doesn't follow (one
    /// stored on another computer) is never looked at, so it keeps no read either.
    pub(crate) fn note_saved_reads(&mut self, items: &[ItemId]) {
        let saved: Vec<ItemId> = items
            .iter()
            .copied()
            .filter(|&id| {
                let Some(m) = self.project.item(id).and_then(|it| it.as_media()) else { return false };
                let (MediaRef::File { path }, Some(read)) = (&m.media, &m.last_read) else { return false };
                let Ok(file) = self.media.follow(path) else { return false };
                stamp(&*self.services, &file).is_none() || crate::doc_path::spelled_out(&file) == read.file
            })
            .collect();
        self.note_reads(&saved);
    }

    /// Keep each of `reads`, a read of the file a path names, as the latest read at that path. An
    /// import's or a link's read is its own item's: another item on the file keeps the source it
    /// opened, and its record, until the watcher reads the file again for it (its record no longer
    /// matches the file, [`Self::apply_media_stamps`]) or a history change gives it the read.
    fn keep_reads(&mut self, reads: impl IntoIterator<Item = (String, FileRecord)>) {
        for (path, read) in reads {
            self.media_stamps.entry(path).or_default().read = Some(read);
        }
    }

    /// [`Self::keep_reads`], and give each read to every item naming its path, where the read was
    /// made for all of them: a look of the watcher's at the file, or a read of the pool's files
    /// opened anew.
    fn give_reads(&mut self, reads: impl IntoIterator<Item = (String, FileRecord)>) {
        let reads: Vec<(String, FileRecord)> = reads.into_iter().collect();
        let paths: BTreeSet<String> = reads.iter().map(|(path, _)| path.clone()).collect();
        self.keep_reads(reads);
        self.take_reads(|path| paths.contains(path));
    }

    /// Forget the reads kept for the project before: another project's history brings back none
    /// of its records.
    pub(crate) fn forget_reads(&mut self) {
        self.pending_reads.awaited.clear();
        self.media_stamps.retain(|_, seen| {
            seen.read = None;
            seen.stamp.is_some()
        });
    }

    /// Each item takes the latest read of the file at the path it names, whichever item, edit or
    /// look it was made for. What was read of a file is a fact about the file, not an edit: the
    /// watcher and the reads of a project opened or of files that came back give it to every item
    /// on the path without an undo step, and an edit's own read (an import, a link) is no less true
    /// once the edit is undone. So the project a history change
    /// brings back (undo, redo, a revert, a roll-back) takes it too: no history change brings back
    /// a record older than what FilmCraft has read of the file since.
    ///
    /// Here, and where a read anew lands, an item's record changes without the read that changes it
    /// opening a source for it, so an item whose record changes lets go of the sources opened under
    /// the old one ([`Self::take_records`]).
    ///
    /// The read that gave an item of `previous`, the project before the history change, its record also gave it the
    /// file's info and identity, and a linked composition's new name to the item and its clips: with the record the item
    /// brought back takes those too. A name or a start timecode the item has from someone's hand stays, as when the file
    /// is read.
    pub(crate) fn take_latest_reads(&mut self, previous: &Project) {
        let newer = self.newer_reads(|_| true);
        for (id, read) in &newer {
            let Some(before) = previous.item(*id) else { continue };
            let Some(known) = before.as_media().filter(|m| m.last_read.as_ref() == Some(read)) else { continue };
            // another file of the same item (a link taken back) has facts of its own
            if self.project.item(*id).and_then(|it| it.as_media()).is_some_and(|m| m.media == known.media) {
                let info = MediaInfo { start_timecode: file_timecode(before), ..known.info.clone() };
                take_facts(Arc::make_mut(&mut self.project), *id, info, known.identity);
            }
        }
        self.take_records(newer);
    }

    /// Each item whose path `at` takes gets the latest read there as its record.
    fn take_reads(&mut self, at: impl Fn(&str) -> bool) {
        let newer = self.newer_reads(at);
        self.take_records(newer);
    }

    /// The items whose paths `at` takes and whose record is not the latest read there, each with that read.
    fn newer_reads(&self, at: impl Fn(&str) -> bool) -> Vec<(ItemId, FileRecord)> {
        self.project
            .items
            .values()
            .filter_map(|it| {
                let m = it.as_media()?;
                let MediaRef::File { path } = &m.media else { return None };
                if !at(path) {
                    return None;
                }
                let read = self.media_stamps.get(path)?.read.as_ref()?;
                (m.last_read.as_ref() != Some(read)).then(|| (it.id, read.clone()))
            })
            .collect()
    }

    /// Each of `newer`'s items records its read, and lets go of the source the pool opened under
    /// its record before, and of its proxy's ([`MediaPool::drop_sources`], which moves its
    /// generation), so it reads the file anew and no picture cached before stands for one read
    /// after. A read moves no offline flag, so the item keeps its offline record: media made
    /// offline still says so to a request that kept it online, and media brought back keeps a
    /// stale slate off it.
    fn take_records(&mut self, newer: Vec<(ItemId, FileRecord)>) {
        if newer.is_empty() {
            return;
        }
        let p = Arc::make_mut(&mut self.project);
        for (id, read) in newer {
            if let Some(m) = p.item_mut(id).and_then(|it| it.as_media_mut()) {
                m.last_read = Some(read);
                self.media.drop_sources(id, OfflineChange::Keep);
            }
        }
    }
}

#[cfg(test)]
mod craft_link_tests {
    use super::{FileRecord, Stamp, as_seen, stamp};

    /// The link file's own stamp, as any other file's is taken.
    fn own_stamp(path: &std::path::Path) -> Stamp {
        let meta = std::fs::metadata(path).unwrap();
        Stamp::new(meta.len(), meta.modified().unwrap())
    }

    #[test]
    fn a_save_of_the_linked_project_moves_the_stamp_of_its_link_file() {
        let root = tempfile::tempdir().unwrap();
        let (link, project) = (root.path().join("intro.craftlink"), root.path().join("intro.ecproj"));
        std::fs::write(&link, br#"{"craftLink":1,"app":"effectcraft","project":"intro.ecproj","target":"12","name":"Intro"}"#).unwrap();
        std::fs::write(&project, b"first save").unwrap();
        let (link_path, project_path) = (link.to_string_lossy().into_owned(), project.to_string_lossy().into_owned());
        let own = own_stamp(&link);
        let first = stamp(&crate::FsServices, &link_path).expect("the link file is there");
        assert_ne!(first, own, "the project's stamp is folded in");
        // a save of another length, so the stamp moves whatever the clock's step
        std::fs::write(&project, b"second save, longer").unwrap();
        let second = stamp(&crate::FsServices, &link_path).expect("the link file is there");
        assert_ne!(second, first, "a save of the project is a change of the link file");
        assert_eq!(own_stamp(&link), own, "the link file itself is as it was");
        assert_eq!(stamp(&crate::FsServices, &project_path), Some(own_stamp(&project)), "any other file keeps its own stamp");
        // what a look records of a link file is the stamp it saw, so the next look finds nothing new
        let read = FileRecord { file: link_path.clone(), stamp: Some(own), identity: None };
        assert_eq!(as_seen(read.clone(), &link_path, Some(second)).stamp, Some(second));
        let other = FileRecord { file: project_path.clone(), stamp: Some(own_stamp(&project)), identity: None };
        assert_eq!(as_seen(other.clone(), &project_path, Some(second)), other, "another file's read is left as read");
    }
}
