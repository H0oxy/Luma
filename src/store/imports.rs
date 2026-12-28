//! Stage the next import revision away from the player. The playlist and its
//! private checkpoint are one file, published by the usual index replacement.
use super::*;

pub(crate) struct ImportEdit {
    library: Library,
    pending: playlists::Pending,
}

impl Library {
    pub(crate) fn import_target(
        &mut self,
        existing: Option<&str>,
        append: bool,
        name: &str,
        source: &str,
    ) -> Option<String> {
        if let Some(pid) = existing {
            let p = self.get_mut(pid)?;
            if append || p.tracks.is_empty() {
                if p.import.is_some() {
                    return None;
                }
                // Reusing an empty playlist must leave its name and source
                // intact if the incoming list is cancelled or cannot be read.
                return Some(pid.to_owned());
            }
        }
        Some(self.insert_playlist(name, source))
    }

    pub(crate) fn import_list(&mut self, pid: &str) -> Option<&mut Playlist> {
        self.changed.insert(pid.to_owned());
        self.get_mut(pid)
    }

    pub(crate) fn prepare_import(self) -> Result<ImportEdit> {
        let path = self.path.as_deref().context("Library is read-only")?;
        let pending = playlists::prepare_snapshot(&self, path, true)?;
        Ok(ImportEdit {
            library: self,
            pending,
        })
    }

    // A concurrent edit (including a position flush on the same revision)
    // wins. The worker must reapply its batch to that newer snapshot.
    pub(crate) fn accepts_import(&self, edit: &ImportEdit) -> bool {
        self.rev == edit.library.rev
            && self.dirty == edit.library.dirty
            && self.save_error == edit.library.save_error
    }

    pub(crate) fn publish_import(&mut self, edit: ImportEdit) -> Result<Option<Library>> {
        debug_assert!(self.accepts_import(&edit));
        let ImportEdit {
            mut library,
            pending,
        } = edit;
        if !pending.commit(&mut library)? {
            return Ok(None);
        }
        library.changed.clear();
        library.rev += 1;
        library.record_write(Ok(()));
        Ok(Some(std::mem::replace(self, library)))
    }
}

impl Playlist {
    // Insert at the saved source rank, keeping the cursor on the same song
    // when an earlier lookup arrives late. Inserts are in ascending order.
    pub(crate) fn insert_import(&mut self, at: usize, row: Value) {
        let len = self.tracks.len();
        if let Some(order) = &mut self.original_order {
            self.mix_pending = true;
            let order = Arc::make_mut(order);
            if at == len {
                order.push(len);
            } else {
                let slot = order[at];
                for value in order.iter_mut().filter(|v| **v >= slot) {
                    *value += 1;
                }
                order.insert(at, slot);
            }
        }
        if at < self.pos {
            self.pos += 1;
        }
        Arc::make_mut(&mut self.tracks).insert(at, row);
    }
}
