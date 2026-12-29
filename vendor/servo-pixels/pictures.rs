/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patches 56 and 57. The rest of them is in servo-net and servo-layout.

use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use servo_base::id::PipelineId;
use webrender_api::ImageKey;

use crate::{CorsStatus, load_from_memory};

/// The pixels of a picture. After the browser got them, only a page that draws with the picture
/// needs them. Until then its file is enough, which is ten times smaller.
#[derive(Clone)]
pub enum Pixels {
    Here(Arc<Vec<u8>>),
    Packed(Arc<Packed>),
}

pub struct Packed {
    file: Arc<Vec<u8>>,
    cors_status: CorsStatus,
    length: usize,
    unpacked: OnceLock<Arc<Vec<u8>>>,
}

impl From<Vec<u8>> for Pixels {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Here(Arc::new(bytes))
    }
}

impl Pixels {
    /// Forgets the pixels, and gets them from this file when somebody asks.
    pub fn let_go(&mut self, file: Arc<Vec<u8>>, cors_status: CorsStatus) {
        *self = Self::Packed(Arc::new(Packed {
            file,
            cors_status,
            length: self.unpacked().len(),
            unpacked: OnceLock::new(),
        }));
    }

    pub fn unpacked(&self) -> &Arc<Vec<u8>> {
        match self {
            Self::Here(bytes) => bytes,
            Self::Packed(packed) => packed.unpacked.get_or_init(|| {
                let image = load_from_memory(&packed.file, packed.cors_status);
                match image.map(|image| image.bytes) {
                    Some(Self::Here(bytes)) if bytes.len() == packed.length => bytes,
                    // This cannot be: the same file was unpacked before. Those who read the
                    // pixels count on their number.
                    _ => Arc::new(vec![0; packed.length]),
                }
            }),
        }
    }
}

impl Deref for Pixels {
    type Target = Vec<u8>;

    fn deref(&self) -> &Vec<u8> {
        self.unpacked()
    }
}

impl MallocSizeOf for Pixels {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        match self {
            Self::Here(bytes) => bytes.len(),
            Self::Packed(packed) => {
                packed.file.len() + packed.unpacked.get().map_or(0, |bytes| bytes.len())
            },
        }
    }
}

/// Where a page shows a picture.
pub struct Shown {
    pub key: ImageKey,
    /// How many windows away. Nothing if it is in the window.
    pub away: f32,
    /// How many pixels of the screen it covers.
    pub covers: (f32, f32),
}

/// Hears where the pictures of a page are, and whether the user looks closer at the page.
pub struct Watcher {
    pub shown: fn(PipelineId, &[Shown]),
    pub zoomed: fn(bool),
}

pub static WATCHER: OnceLock<Watcher> = OnceLock::new();
