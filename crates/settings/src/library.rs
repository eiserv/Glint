//! The list of available cursor sources and their thumbnails.

use crate::gfx::{Bitmap, Gfx};
use glint_core::config::Rgb;
use glint_core::designs::{Collection, DESIGNS};
use glint_core::raster::CursorImage;
use glint_core::CursorRole;
use glint_platform::cursors::{self, Source};
use glint_platform::store::Store;
use std::collections::HashMap;
use windows::Win32::UI::WindowsAndMessaging::DestroyCursor;

/// Images decoded per frame, so a page with many designs still opens at once.
const PER_FRAME: usize = 8;

pub struct Entry {
    pub source: String,
    pub name: String,
    /// Title of the section in the overview.
    pub section: &'static str,
}

pub struct Library {
    pub entries: Vec<Entry>,
    thumbnails: HashMap<(String, CursorRole, u32), Option<Bitmap>>,
    budget: usize,
    /// Some thumbnails are still missing.
    pub pending: bool,
}

impl Library {
    pub fn new(store: &Store) -> Self {
        let entry = |section, source: String, name: &str| Entry { source, name: name.into(), section };
        let mut entries = Vec::new();
        for (collection, title) in Collection::ALL {
            let designs = DESIGNS.iter().filter(|d| d.collection == collection);
            entries.extend(designs.map(|d| entry(title, format!("builtin:{}", d.id), d.name)));
        }
        entries.extend(store.packs().iter().map(|p| entry("Imported", format!("pack:{}", p.id), &p.name)));
        entries.push(entry("Windows", "windows".into(), "Windows"));
        entries.extend(cursors::schemes().iter().map(|s| entry("Windows", format!("scheme:{s}"), s)));
        Self { entries, thumbnails: HashMap::new(), budget: 0, pending: false }
    }

    pub fn name(&self, source: &str) -> &str {
        self.entries.iter().find(|e| e.source == source).map_or("Missing", |e| &e.name)
    }

    pub fn begin_frame(&mut self) {
        self.budget = PER_FRAME;
        self.pending = false;
    }

    pub fn forget_images(&mut self) {
        self.thumbnails.clear();
    }

    pub fn thumbnail(
        &mut self,
        gfx: &Gfx,
        store: &Store,
        source: &str,
        role: CursorRole,
        size: u32,
        accent: Rgb,
    ) -> Option<Bitmap> {
        let key = (source.to_owned(), role, size);
        if let Some(known) = self.thumbnails.get(&key) {
            return known.clone();
        }
        if self.budget == 0 {
            self.pending = true;
            return None;
        }
        self.budget -= 1;
        let bitmap = image(store, source, role, size, accent).and_then(|c| gfx.bitmap(&c.image).ok());
        self.thumbnails.insert(key, bitmap.clone());
        bitmap
    }
}

/// Loads the first frame of a cursor. The engine may have replaced the system cursors, so native
/// ones are read from their files.
pub fn image(store: &Store, source: &str, role: CursorRole, size: u32, accent: Rgb) -> Option<CursorImage> {
    let resolved = cursors::resolve(source, role, store);
    if let Source::Design(design) = resolved {
        return Some(design.render(role, size, accent, 0));
    }
    let cursor = cursors::load(&resolved, role, size, accent)
        .or_else(|| cursors::load_file(&cursors::native_file(role)?, size))?;
    let image = cursors::capture(cursor, 0);
    let _ = unsafe { DestroyCursor(cursor) };
    image
}
