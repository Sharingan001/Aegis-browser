/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 61: keeps the programs of the graphics card for the next start. Each takes 50 to
//! 250 ms to compile, when a page first needs it, and everything stands still for so long.
//! The file says nothing about pages. There is none for tabs that keep nothing.

use std::fs;
use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use log::warn;
use rustc_hash::FxHashMap;
use webrender::{ProgramBinary, ProgramCache, ProgramCacheObserver, ProgramSourceDigest};

const FILE: &str = "shaders";
/// All of them together have less than 10 MB.
const MOST_BYTES: u64 = 64 << 20;

type Programs = Vec<Arc<ProgramBinary>>;

pub(crate) struct ShaderStore {
    found: FxHashMap<ProgramSourceDigest, Arc<ProgramBinary>>,
    /// New ones, or one that the card does not take any more.
    changes: Sender<Change>,
}

enum Change {
    New(Programs),
    Failed(ProgramSourceDigest),
}

impl ShaderStore {
    pub(crate) fn cache(folder: Option<&Path>) -> Option<Rc<ProgramCache>> {
        let path = folder?.join(FILE);
        let found: FxHashMap<_, _> = read(&path)
            .unwrap_or_default()
            .into_iter()
            .map(|program| (program.source_digest().clone(), program))
            .collect();
        let (changes, news) = channel();
        let known = found.clone();
        thread::Builder::new()
            .name("ShaderStore".into())
            .spawn(move || write_changes(&path, known, &news))
            .ok()?;
        Some(ProgramCache::new(Some(Box::new(Self { found, changes }))))
    }
}

impl ProgramCacheObserver for ShaderStore {
    fn save_shaders_to_disk(&self, entries: Programs) {
        let _ = self.changes.send(Change::New(entries));
    }

    fn set_startup_shaders(&self, _: Programs) {}

    fn try_load_shader_from_disk(&self, digest: &ProgramSourceDigest, cache: &Rc<ProgramCache>) {
        if let Some(program) = self.found.get(digest) {
            cache.load_program_binary(program.clone());
        }
    }

    /// After a new driver, for example. It is compiled again and then saved.
    fn notify_program_binary_failed(&self, program: &Arc<ProgramBinary>) {
        let failed = Change::Failed(program.source_digest().clone());
        let _ = self.changes.send(failed);
    }
}

fn write_changes(
    path: &Path,
    mut known: FxHashMap<ProgramSourceDigest, Arc<ProgramBinary>>,
    news: &Receiver<Change>,
) {
    while let Ok(first) = news.recv() {
        // A page needs several at once.
        thread::sleep(Duration::from_secs(2));
        for change in std::iter::once(first).chain(news.try_iter()) {
            match change {
                Change::New(programs) => known.extend(
                    programs
                        .into_iter()
                        .map(|program| (program.source_digest().clone(), program)),
                ),
                Change::Failed(digest) => {
                    known.remove(&digest);
                },
            }
        }
        if let Err(error) = write(path, &known.values().cloned().collect()) {
            warn!("The programs of the graphics card were not saved: {error}");
        }
    }
}

fn sum(bytes: &[u8]) -> [u8; 8] {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish().to_le_bytes()
}

/// A file that is damaged counts as none: the driver must not get it.
fn read(path: &PathBuf) -> Option<Programs> {
    if fs::metadata(path).ok()?.len() > MOST_BYTES {
        return None;
    }
    let file = fs::read(path).ok()?;
    let (check, bytes) = file.split_first_chunk::<8>()?;
    if *check != sum(bytes) {
        return None;
    }
    bincode::deserialize(bytes).ok()
}

fn write(path: &Path, programs: &Programs) -> std::io::Result<()> {
    let bytes = bincode::serialize(programs).map_err(std::io::Error::other)?;
    let new = path.with_extension("new");
    fs::write(&new, [&sum(&bytes)[..], &bytes].concat())?;
    fs::rename(&new, path)
}
