//! Whether an edit left the project as it was, for [`crate::Session::edit`], without walking what
//! it did not touch.

use std::sync::Arc;

use filmcraft_project::{ItemKind, Project, ProjectItem};

/// One shared value, or two equal ones. An edit works on a shallow copy of the project, so the
/// timelines, scripts and transcripts it did not touch are still the same allocation: they are
/// not walked.
fn same<T: PartialEq + ?Sized>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

fn same_kind(a: &ItemKind, b: &ItemKind) -> bool {
    match (a, b) {
        (ItemKind::Sequence(x), ItemKind::Sequence(y)) => same(x, y),
        (ItemKind::Script(x), ItemKind::Script(y)) => same(x, y),
        _ => a == b,
    }
}

fn same_item(a: &ProjectItem, b: &ProjectItem) -> bool {
    // every field is named, so one added to `ProjectItem` has to be compared here too
    let ProjectItem { id, name, label, custom_label_color, kind, metadata, created, split } = a;
    *id == b.id
        && *created == b.created
        && *label == b.label
        && *custom_label_color == b.custom_label_color
        && *name == b.name
        && *split == b.split
        && *metadata == b.metadata
        && same_kind(kind, &b.kind)
}

/// `now == was`, except that a shared part (a timeline, a script, a transcript) still the same
/// allocation is equal without being compared field by field.
pub(crate) fn unchanged(was: &Project, now: &Project) -> bool {
    // every field is named, so one added to `Project` has to be compared here too
    let Project {
        name,
        custom_colors,
        custom_color_names,
        settings,
        root,
        items,
        next_id,
        luts,
        transcripts,
        search_bins,
        source_graphics,
        narrations,
        notes,
        saved_media_paths,
        // tells edits apart and is no part of the content
        edit_stamp: _,
    } = now;
    *next_id == was.next_id
        && items.len() == was.items.len()
        && transcripts.len() == was.transcripts.len()
        && items.iter().zip(&was.items).all(|((i, a), (j, b))| i == j && same_item(a, b))
        && transcripts.iter().zip(&was.transcripts).all(|((i, a), (j, b))| i == j && same(a, b))
        && *name == was.name
        && *custom_colors == was.custom_colors
        && *custom_color_names == was.custom_color_names
        && *settings == was.settings
        && *root == was.root
        && *luts == was.luts
        && *search_bins == was.search_bins
        && *source_graphics == was.source_graphics
        && *narrations == was.narrations
        && *notes == was.notes
        && *saved_media_paths == was.saved_media_paths
}
