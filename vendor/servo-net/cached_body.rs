/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 96: the cache keeps files packed, if that makes them smaller. Most of it are scripts
//! and styles, which become a fourth. YouTube alone has 33 MB of them.

use std::fmt;
use std::sync::Arc as StdArc;

use log::error;
use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use net_traits::response::ResponseBody;
use parking_lot::Mutex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use servo_arc::Arc;

/// Smaller files are not worth it.
const SMALLEST: usize = 16 << 10;
/// Packs 300 MB in a second, and unpacks 1,000.
const LEVEL: i32 = 3;

type Body = Arc<Mutex<ResponseBody>>;

enum Kept {
    Here(Body),
    /// A complete file, and how long it is.
    Packed(Vec<u8>, usize),
}

#[derive(Clone)]
pub(crate) struct CachedBody(StdArc<Mutex<Kept>>);

impl CachedBody {
    pub(crate) fn new(body: Body) -> Self {
        Self(StdArc::new(Mutex::new(Kept::Here(body))))
    }

    pub(crate) fn of(bytes: Vec<u8>) -> Self {
        Self::new(Arc::new(Mutex::new(ResponseBody::Done(bytes))))
    }

    /// What a response shows. Nothing if it cannot be unpacked, so that it is loaded again.
    pub(crate) fn get(&self) -> Option<Body> {
        match &*self.0.lock() {
            Kept::Here(body) => Some(body.clone()),
            Kept::Packed(file, length) => match zstd::bulk::decompress(file, *length) {
                Ok(bytes) if bytes.len() == *length => {
                    Some(Arc::new(Mutex::new(ResponseBody::Done(bytes))))
                },
                _ => {
                    error!("A cached file of {length} bytes cannot be unpacked");
                    None
                },
            },
        }
    }

    pub(crate) fn is_done(&self) -> bool {
        match &*self.0.lock() {
            Kept::Here(body) => body.lock().is_done(),
            Kept::Packed(..) => true,
        }
    }

    pub(crate) fn is_receiving(&self) -> bool {
        match &*self.0.lock() {
            Kept::Here(body) => matches!(&*body.lock(), ResponseBody::Receiving(_)),
            Kept::Packed(..) => false,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        match &*self.0.lock() {
            Kept::Here(body) => *body.lock() == ResponseBody::Empty,
            Kept::Packed(..) => false,
        }
    }

    /// How much memory a complete file takes here.
    pub(crate) fn room(&self) -> usize {
        match &*self.0.lock() {
            Kept::Here(body) => match &*body.lock() {
                ResponseBody::Done(bytes) => bytes.len(),
                _ => 0,
            },
            Kept::Packed(file, _) => file.len(),
        }
    }

    /// Packs a complete file. This can take 30 ms, so nobody should wait for it. Responses that have
    /// it already keep it as it is.
    pub(crate) fn pack(&self) {
        let body = match &*self.0.lock() {
            Kept::Here(body) => body.clone(),
            Kept::Packed(..) => return,
        };
        let (file, length) = match &*body.lock() {
            ResponseBody::Done(bytes) if bytes.len() >= SMALLEST => {
                let Ok(file) = zstd::bulk::compress(bytes, LEVEL) else {
                    return;
                };
                (file, bytes.len())
            },
            _ => return,
        };
        // Pictures and letters are packed already.
        if file.len() > length / 4 * 3 {
            return;
        }
        let mut file = file;
        file.shrink_to_fit();
        *self.0.lock() = Kept::Packed(file, length);
    }
}

impl fmt::Debug for CachedBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CachedBody({} bytes)", self.room())
    }
}

impl MallocSizeOf for CachedBody {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        self.room()
    }
}

impl Serialize for CachedBody {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let body = self
            .get()
            .ok_or_else(|| serde::ser::Error::custom("cannot be unpacked"))?;
        let body = body.lock();
        body.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for CachedBody {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let body = ResponseBody::deserialize(deserializer)?;
        Ok(Self::new(Arc::new(Mutex::new(body))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes_of(body: &CachedBody) -> Vec<u8> {
        match &*body.get().unwrap().lock() {
            ResponseBody::Done(bytes) => bytes.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn text_is_packed_and_comes_back() {
        let text = "function name() { return 7; }\n".repeat(9000).into_bytes();
        let body = CachedBody::of(text.clone());
        let before = body.get().unwrap();
        body.pack();
        assert!(body.room() < text.len() / 4 && body.is_done() && !body.is_empty());
        assert_eq!(bytes_of(&body), text);
        // Who had it before still has it.
        assert!(matches!(&*before.lock(), ResponseBody::Done(bytes) if *bytes == text));
        body.pack();
        assert_eq!(bytes_of(&body), text);
    }

    #[test]
    fn what_is_small_or_packed_or_on_its_way_stays() {
        let mut number = 1_u64;
        let noise: Vec<u8> = (0..200_000)
            .map(|_| {
                number = number.wrapping_mul(6364136223846793005).wrapping_add(9);
                (number >> 56) as u8
            })
            .collect();
        for bytes in [noise, vec![7; 900], vec![]] {
            let body = CachedBody::of(bytes.clone());
            body.pack();
            assert_eq!((body.room(), bytes_of(&body)), (bytes.len(), bytes));
        }
        let receiving = Arc::new(Mutex::new(ResponseBody::Receiving(vec![7; 90_000])));
        let body = CachedBody::new(receiving.clone());
        body.pack();
        assert!(body.is_receiving() && !body.is_done() && body.room() == 0);
        // The network goes on to write to the same one.
        *receiving.lock() = ResponseBody::Done(vec![8; 90_000]);
        assert!(body.is_done());
        body.pack();
        assert_eq!(bytes_of(&body), vec![8; 90_000]);
    }

    #[test]
    fn a_damaged_file_is_loaded_again() {
        let body = CachedBody::of(vec![7; 90_000]);
        body.pack();
        if let Kept::Packed(file, _) = &mut *body.0.lock() {
            file.truncate(5);
        }
        assert!(body.get().is_none());
    }
}
