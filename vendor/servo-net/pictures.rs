/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 57: the browser keeps only the pictures that a page may soon show. A feed that
//! never ends has more of them than the memory of a computer. Those that are far away become a
//! small preview when there are too many. They are unpacked again before the user gets there.
//! A photo is given to the browser as large as it is shown, not as large as it was taken.

use std::mem;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant};

use paint_api::{CrossProcessPaintApi, SerializableImageData};
use parking_lot::Mutex;
use pixels::pictures::{Shown, Watcher};
use pixels::{CorsStatus, RasterImage, load_from_memory};
use rustc_hash::FxHashMap;
use servo_base::generic_channel::GenericSharedMemory;
use servo_base::id::PipelineId;
use servo_base::threadpool::ThreadPool;
use webrender_api::{ImageDescriptor, ImageKey};

/// Smaller ones are not worth it.
const WATCHED: usize = 256 << 10;
/// From here on the page forgets the pixels that the browser has got. A page with comments has
/// hundreds of small pictures of people.
const FORGOTTEN: usize = 16 << 10;
/// The browser keeps so much of each process. Pictures that are near do not count as too many.
const LIMIT: usize = 128 << 20;
/// Until it is known how large a picture is shown, it gets no more than this.
const FIRST: usize = 16 << 20;
/// How many windows away a picture is unpacked, and given up.
const NEAR: f32 = 3.0;
const FAR: f32 = 4.0;
/// A new picture may still be on its way into the page.
const NEW: Duration = Duration::from_secs(10);
/// How large a preview is.
const PREVIEW: i32 = 64;

/// What the browser gets of a picture. Each level halves its sides.
struct Version {
    descriptor: ImageDescriptor,
    pixels: Vec<u8>,
}

impl Version {
    fn of(image: &RasterImage) -> Self {
        let (descriptor, pixels, _) = image.webrender_image_descriptor_and_data_for_frame(0);
        Self {
            descriptor,
            pixels: pixels.to_vec(),
        }
    }

    /// Four pixels become one. At an odd end there are only two, or one.
    fn halve(&mut self) {
        let size = self.descriptor.size;
        let (width, height) = (size.width as usize, size.height as usize);
        let row = |y: usize| &self.pixels[y * width * 4..][..width * 4];
        let mut half = Vec::with_capacity(width.div_ceil(2) * height.div_ceil(2) * 4);
        for y in (0..height).step_by(2) {
            let (above, below) = (row(y), row((y + 1).min(height - 1)));
            for (above, below) in above.chunks(8).zip(below.chunks(8)) {
                let right = above.len() - 4;
                half.extend((0..4).map(|i| {
                    let sum = [above[i], above[right + i], below[i], below[right + i]];
                    ((sum.into_iter().map(u16::from).sum::<u16>() + 2) / 4) as u8
                }));
            }
        }
        self.pixels = half;
        self.descriptor.size.width = width.div_ceil(2) as i32;
        self.descriptor.size.height = height.div_ceil(2) as i32;
    }

    fn data(&self) -> SerializableImageData {
        SerializableImageData::Raw(GenericSharedMemory::from_bytes(&self.pixels))
    }
}

/// A picture that is ready for the browser. Made on a thread that nobody waits for.
pub(crate) struct Ready {
    descriptor: ImageDescriptor,
    data: SerializableImageData,
    animated: bool,
    watched: Option<Watched>,
}

struct Watched {
    packed: Arc<Vec<u8>>,
    cors: CorsStatus,
    preview: Version,
    size: (u32, u32),
    level: u32,
}

/// Prepares a picture, and forgets its pixels here if they can be unpacked again.
pub(crate) fn prepare(image: &mut RasterImage, packed: Option<&Arc<Vec<u8>>>) -> Ready {
    let large = packed.filter(|_| image.bytes.len() >= WATCHED);
    let ready = match large {
        Some(packed) if !image.should_animate() => {
            let mut version = Version::of(image);
            let mut level = 0;
            while version.pixels.len() > FIRST {
                version.halve();
                level += 1;
            }
            let (descriptor, data) = (version.descriptor, version.data());
            while version.descriptor.size.width.max(version.descriptor.size.height) > PREVIEW {
                version.halve();
            }
            Ready {
                descriptor,
                data,
                animated: false,
                watched: Some(Watched {
                    packed: packed.clone(),
                    cors: image.cors_status,
                    preview: version,
                    size: (image.metadata.width, image.metadata.height),
                    level,
                }),
            }
        },
        _ => {
            let (descriptor, data, animated) =
                image.webrender_image_descriptor_and_data_for_frame(0);
            Ready {
                descriptor,
                data: SerializableImageData::Raw(data),
                animated,
                watched: None,
            }
        },
    };
    let pixels = image.bytes.len();
    let small = packed.filter(|file| pixels >= FORGOTTEN && file.len() < pixels / 2);
    if let Some(packed) = large.or(small) {
        image.bytes.let_go(packed.clone(), image.cors_status);
    }
    ready
}

struct Picture {
    owner: PipelineId,
    paint_api: CrossProcessPaintApi,
    is: Watched,
    /// The browser has only the preview.
    given_up: bool,
    /// How many windows away it is, and how many pixels it covers there.
    away: f32,
    covers: (f32, f32),
    seen: bool,
    since: Instant,
    /// It is being unpacked.
    busy: bool,
}

impl Picture {
    fn bytes(&self) -> usize {
        if self.given_up {
            return 0;
        }
        ((self.is.size.0 >> self.is.level) as usize * (self.is.size.1 >> self.is.level) as usize) * 4
    }

    /// The smallest version that has a pixel for each that it covers.
    fn level(&self, zoomed: bool) -> u32 {
        let enough = |level: u32| {
            (self.is.size.0 >> level) as f32 >= self.covers.0 &&
                (self.is.size.1 >> level) as f32 >= self.covers.1
        };
        if zoomed {
            return 0;
        }
        (1..=4).take_while(|level| enough(*level)).last().unwrap_or(0)
    }

    fn may_go(&self) -> bool {
        !self.given_up &&
            !self.busy &&
            self.away > FAR &&
            (self.seen || self.since.elapsed() > NEW)
    }
}

#[derive(Default)]
struct Pictures {
    all: FxHashMap<ImageKey, Picture>,
    /// The user looks closer at the page.
    zoomed: bool,
}

static PICTURES: LazyLock<Mutex<Pictures>> = LazyLock::new(Default::default);

/// Hears from the layout where the pictures are.
pub(crate) fn watch() {
    let _ = pixels::pictures::WATCHER.set(Watcher { shown, zoomed });
}

/// Gives a picture to the browser.
pub(crate) fn add(paint_api: &CrossProcessPaintApi, owner: PipelineId, key: ImageKey, ready: Ready) {
    let mut pictures = PICTURES.lock();
    paint_api.add_image(key, ready.descriptor, ready.data, ready.animated);
    if let Some(is) = ready.watched {
        let picture = Picture {
            owner,
            paint_api: paint_api.clone(),
            is,
            given_up: false,
            away: f32::INFINITY,
            covers: (0.0, 0.0),
            seen: false,
            since: Instant::now(),
            busy: false,
        };
        pictures.all.insert(key, picture);
        pictures.settle();
    }
}

/// The browser is about to forget these pictures.
pub(crate) fn remove(keys: impl Iterator<Item = ImageKey>) {
    let mut pictures = PICTURES.lock();
    for key in keys {
        pictures.all.remove(&key);
    }
}

fn shown(owner: PipelineId, shown: &[Shown]) {
    let mut pictures = PICTURES.lock();
    let mut places: FxHashMap<ImageKey, (f32, (f32, f32))> = Default::default();
    for shown in shown {
        if pictures.all.contains_key(&shown.key) {
            let place = places.entry(shown.key).or_insert((f32::INFINITY, (0.0, 0.0)));
            place.0 = place.0.min(shown.away);
            place.1.0 = place.1.0.max(shown.covers.0);
            place.1.1 = place.1.1.max(shown.covers.1);
        }
    }
    for (key, picture) in &mut pictures.all {
        if picture.owner != owner {
            continue;
        }
        match places.get(key) {
            Some((away, covers)) => {
                (picture.away, picture.covers, picture.seen) = (*away, *covers, true);
                picture.since = Instant::now();
            },
            None => picture.away = f32::INFINITY,
        }
    }
    pictures.settle();
}

fn zoomed(zoomed: bool) {
    let mut pictures = PICTURES.lock();
    if mem::replace(&mut pictures.zoomed, zoomed) != zoomed {
        pictures.settle();
    }
}

impl Pictures {
    fn settle(&mut self) {
        let zoomed = self.zoomed;
        for (key, picture) in &mut self.all {
            let level = picture.level(zoomed);
            if !picture.busy &&
                picture.away <= NEAR &&
                (picture.given_up || level < picture.is.level)
            {
                picture.busy = true;
                unpack(*key, level, picture.is.packed.clone(), picture.is.cors);
            }
        }

        let mut kept: usize = self.all.values().map(Picture::bytes).sum();
        if kept <= LIMIT {
            return;
        }
        let mut far: Vec<_> = self.all.iter_mut().filter(|(_, p)| p.may_go()).collect();
        far.sort_by(|(_, a), (_, b)| b.away.total_cmp(&a.away).then(a.since.cmp(&b.since)));
        for (key, picture) in far {
            if kept <= LIMIT {
                break;
            }
            kept -= picture.bytes();
            picture.given_up = true;
            let preview = &picture.is.preview;
            picture.paint_api.update_image(*key, preview.descriptor, preview.data(), None);
        }
    }
}

fn unpack(key: ImageKey, level: u32, packed: Arc<Vec<u8>>, cors: CorsStatus) {
    static POOL: OnceLock<Arc<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(ThreadPool::global).spawn(move || {
        // It could be unpacked before, so it can be now.
        let Some(image) = load_from_memory(&packed, cors) else {
            return;
        };
        let mut version = Version::of(&image);
        drop(image);
        for _ in 0..level {
            version.halve();
        }
        let data = version.data();
        let mut pictures = PICTURES.lock();
        // It may be gone from the page since.
        let Some(picture) = pictures.all.get_mut(&key) else {
            return;
        };
        (picture.given_up, picture.busy, picture.is.level) = (false, false, level);
        picture.paint_api.update_image(key, version.descriptor, data, None);
        picture.paint_api.generate_frame(vec![key.into()]);
        pictures.settle();
    });
}
