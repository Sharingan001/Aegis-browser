//! The camera, for pages that the user lets see it (D-092). Only the process of the window opens
//! it, never that of a page. A page asks for each single picture, and [`Gate`] answers only while
//! the user has said yes, the tab is in front and nobody pressed "stop". If the page asks no more,
//! the camera goes off by itself.

use std::collections::HashMap;
use std::hash::Hash;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR,
    MF_VERSION, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromMediaSource,
    MFEnumDeviceSources, MFMediaType_Video, MFSTARTUP_LITE, MFStartup, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::core::w;

/// The name under which the engine asks for pictures. Names that end so lead nowhere (RFC 2606),
/// and requests for it never leave this process.
pub const HOST: &str = "camera.invalid";
/// Only the engine can set it. Pages may not send names that begin like this.
pub const MARK: &str = "sec-aegis-camera";

/// Without a question for a picture for this long, the camera goes off.
const REST: Duration = Duration::from_secs(3);
/// How much later than its first question a page can be announced.
const LATE: Duration = Duration::from_secs(1);
/// How many questions of one tab may wait. A page can ask as often as it likes.
pub const MOST: usize = 4;
/// The usual size, and the largest and the smallest that a page can wish for.
const USUAL: Size = (640, 480);
const LARGEST: Size = (1920, 1080);
const SMALLEST: Size = (160, 120);

/// Width and height.
pub type Size = (u32, u32);

/// A picture in NV12: a light value for each point, and after them a color for each four.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub size: Size,
    pub data: Vec<u8>,
}

impl Picture {
    /// As the page gets it: width and height with four bytes each, then the points.
    pub fn into_bytes(self) -> Vec<u8> {
        let (width, height) = self.size;
        let mut bytes = Vec::with_capacity(8 + self.data.len());
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        bytes.extend(self.data);
        bytes
    }
}

/// Why there is no picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// This computer has no camera.
    Missing,
    /// Windows does not give it to programs, by the user's choice there.
    Forbidden,
    /// Another program has it, or it failed.
    Broken(String),
}

/// The cameras of this computer. The tests have some of their own.
pub trait Cameras: Send + Sync {
    /// Turns the first one on. It goes off when the result is dropped.
    fn open(&self, wish: Size) -> Result<Box<dyn Eye>, Fault>;
}

/// A camera that is on.
pub trait Eye {
    /// Waits for the next picture.
    fn look(&mut self) -> Result<Picture, Fault>;
}

/// What the page gets for a question.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Picture(Picture),
    /// The user said no, or it is not for this page.
    Refused,
    /// The user or the page has ended it.
    Ended,
    Failed(Fault),
}

/// From the thread of the camera with this number.
pub struct News(u64, Result<Picture, Fault>);

/// A camera at work. Dropping it turns it off.
struct Running<K> {
    number: u64,
    tab: K,
    size: Size,
    wanted: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    asked: Instant,
}

impl<K> Drop for Running<K> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// The page that asks. `origin` is its scheme, name and port, and `number` tells it from every other
/// page, also from the same one after it was loaded again.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub origin: String,
    pub number: String,
}

/// Decides who sees something. `K` is a tab, and `L` a question that waits for its answer.
pub struct Gate<K, L> {
    cameras: Arc<dyn Cameras>,
    tell: Tell,
    /// The tab that the user looks at, with the sign of the camera in sight.
    front: Option<K>,
    /// What the user said about the page that is open in a tab.
    said: HashMap<K, bool>,
    /// Which page asked in a tab, and when for the first time.
    pages: HashMap<K, (Page, Instant)>,
    /// Questions that wait for the user.
    asking: Vec<(K, L)>,
    /// Questions that wait for a picture.
    waiting: Vec<(K, L)>,
    wishes: HashMap<K, Size>,
    running: Option<Running<K>>,
    last: u64,
    /// Held while the camera is on. The old one needs a moment to go off, and Windows does not
    /// give it to two.
    one: Arc<Mutex<()>>,
}

/// What a page wishes for, within what makes sense.
pub fn sensible((width, height): (Option<u32>, Option<u32>)) -> Size {
    let (width, height) = match (width, height) {
        (None, None) => USUAL,
        (Some(width), None) => (width, width / 4 * 3),
        (None, Some(height)) => (height / 3 * 4, height),
        (Some(width), Some(height)) => (width, height),
    };
    (
        width.clamp(SMALLEST.0, LARGEST.0),
        height.clamp(SMALLEST.1, LARGEST.1),
    )
}

impl<K: Copy + Eq + Hash, L> Gate<K, L> {
    pub fn new(cameras: Arc<dyn Cameras>, tell: Tell) -> Self {
        Self {
            cameras,
            tell,
            front: None,
            said: HashMap::new(),
            pages: HashMap::new(),
            asking: Vec::new(),
            waiting: Vec::new(),
            wishes: HashMap::new(),
            running: None,
            last: 0,
            one: Arc::default(),
        }
    }

    /// A page asks for a picture. `always` says that the user allowed its site for good. Returns the
    /// questions that are refused at once, and whether the user has to be asked now.
    pub fn ask(
        &mut self,
        tab: K,
        page: Page,
        question: L,
        wish: Size,
        always: bool,
    ) -> (Vec<L>, bool) {
        // What the user said to one page never counts for another.
        let mut refused = match self.pages.get(&tab) {
            Some((old, _)) if *old == page => Vec::new(),
            _ => {
                let refused = self.leave(tab);
                self.pages.insert(tab, (page, Instant::now()));
                refused
            }
        };
        let count = |all: &[(K, L)]| all.iter().filter(|(t, _)| *t == tab).count();
        let old = self.wishes.entry(tab).or_insert(wish);
        *old = (old.0.max(wish.0), old.1.max(wish.1));
        match self.said.get(&tab) {
            Some(false) => refused.push(question),
            None if !always => {
                let before = count(&self.asking);
                if before < MOST {
                    self.asking.push((tab, question));
                    return (refused, before == 0);
                }
                refused.push(question);
            }
            _ if count(&self.waiting) < MOST => {
                self.waiting.push((tab, question));
                self.run();
            }
            _ => refused.push(question),
        }
        (refused, false)
    }

    /// The user answered for the page in this tab. Returns the questions that are refused.
    pub fn answer(&mut self, tab: K, yes: bool) -> Vec<L> {
        self.said.insert(tab, yes);
        let mine = Self::take(&mut self.asking, tab);
        if !yes {
            return mine;
        }
        self.waiting.extend(mine.into_iter().map(|q| (tab, q)));
        self.run();
        Vec::new()
    }

    /// The tab that the user sees now, together with the sign that the camera is on.
    pub fn show(&mut self, front: Option<K>) {
        self.front = front;
        if self.running.as_ref().is_some_and(|r| Some(r.tab) != front) {
            self.running = None;
        }
        self.run();
    }

    /// The page has stopped what it showed. The camera goes off after the picture that is on its
    /// way, unless the page asks again. Many stop it and begin at once with another size.
    pub fn pause(&mut self, tab: K) {
        self.wishes.remove(&tab);
        if let Some(running) = self.running.as_mut().filter(|r| r.tab == tab) {
            let long_ago = Instant::now().checked_sub(REST);
            running.asked = long_ago.unwrap_or(running.asked);
        }
    }

    /// The user pressed "stop". The page cannot begin again. Returns the questions that have ended.
    pub fn stop(&mut self, tab: K) -> Vec<L> {
        self.said.insert(tab, false);
        self.end(tab)
    }

    fn end(&mut self, tab: K) -> Vec<L> {
        self.off(tab);
        let mut ended = Self::take(&mut self.waiting, tab);
        ended.extend(Self::take(&mut self.asking, tab));
        ended
    }

    /// The tab shows a page of this origin now. Returns the questions that have ended.
    pub fn shows(&mut self, tab: K, origin: &str) -> Vec<L> {
        self.leave_if(tab, |page, _| page.origin != origin)
    }

    /// A new page begins in this tab. The message can come after its first question, so one that
    /// has just asked is taken for the new one.
    pub fn begins(&mut self, tab: K) -> Vec<L> {
        self.leave_if(tab, |_, since| since.elapsed() > LATE)
    }

    fn leave_if(&mut self, tab: K, gone: impl Fn(&Page, Instant) -> bool) -> Vec<L> {
        match self.pages.get(&tab) {
            Some((page, since)) if gone(page, *since) => self.leave(tab),
            _ => Vec::new(),
        }
    }

    /// The page in this tab is gone, and what the user said to it. Returns the questions that nobody
    /// waits for any more.
    pub fn leave(&mut self, tab: K) -> Vec<L> {
        let ended = self.end(tab);
        self.said.remove(&tab);
        self.pages.remove(&tab);
        self.wishes.remove(&tab);
        ended
    }

    /// Takes in what the camera saw. Returns the questions with their answers.
    pub fn hear(&mut self, News(number, seen): News) -> Vec<(L, Reply)> {
        let Some(tab) = self.running.as_ref().filter(|r| r.number == number) else {
            return Vec::new(); // from a camera that is off already
        };
        let tab = tab.tab;
        let reply = match seen {
            Ok(picture) => Reply::Picture(picture),
            Err(fault) => {
                self.off(tab);
                Reply::Failed(fault)
            }
        };
        let mine = Self::take(&mut self.waiting, tab);
        mine.into_iter().map(|q| (q, reply.clone())).collect()
    }

    /// Turns the camera off if no page asks any more. Call it again at [`Self::rests_at`].
    pub fn rest(&mut self, now: Instant) {
        if self.rests_at().is_some_and(|at| at <= now) {
            self.running = None;
        }
    }

    /// When nobody will have asked for long enough. Never while somebody waits.
    pub fn rests_at(&self) -> Option<Instant> {
        let running = self.running.as_ref()?;
        let waits = self.waiting.iter().any(|(tab, _)| *tab == running.tab);
        (!waits).then(|| running.asked + REST)
    }

    /// Whether the page in this tab waits for an answer of the user.
    pub fn waits_for_user(&self, tab: K) -> bool {
        self.asking.iter().any(|(t, _)| *t == tab)
    }

    /// The tab whose page sees something now.
    pub fn on(&self) -> Option<K> {
        self.running.as_ref().map(|running| running.tab)
    }

    fn off(&mut self, tab: K) {
        if self.on() == Some(tab) {
            self.running = None;
        }
    }

    fn take(all: &mut Vec<(K, L)>, tab: K) -> Vec<L> {
        let (mine, others) = std::mem::take(all)
            .into_iter()
            .partition(|(t, _)| *t == tab);
        *all = others;
        let mine: Vec<(K, L)> = mine;
        mine.into_iter().map(|(_, question)| question).collect()
    }

    /// Gets the next picture for the tab in front, if its page waits for one.
    fn run(&mut self) {
        let waits = |tab: &K| self.waiting.iter().any(|(t, _)| t == tab);
        let Some(tab) = self.front.filter(waits) else {
            return;
        };
        let size = self.wishes.get(&tab).copied().unwrap_or(USUAL);
        let fits = |r: &Running<K>| r.tab == tab && r.size.0 >= size.0 && r.size.1 >= size.1;
        if !self.running.as_ref().is_some_and(fits) {
            // The old one goes off first. Two cannot have the same camera.
            self.running = None;
            self.last += 1;
            self.running = Some(self.start(tab, size));
        }
        if let Some(running) = &mut self.running {
            running.asked = Instant::now();
            running.wanted.store(true, Ordering::Release);
        }
    }

    fn start(&self, tab: K, size: Size) -> Running<K> {
        let (wanted, stop) = (
            Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicBool::new(false)),
        );
        let running = Running {
            number: self.last,
            tab,
            size,
            wanted: wanted.clone(),
            stop: stop.clone(),
            asked: Instant::now(),
        };
        let (cameras, tell, number) = (self.cameras.clone(), self.tell.clone(), self.last);
        let one = self.one.clone();
        std::thread::spawn(move || {
            let _only = one.lock().unwrap_or_else(PoisonError::into_inner);
            let mut eye = None;
            while !stop.load(Ordering::Acquire) {
                let seen = match &mut eye {
                    None => match cameras.open(size) {
                        Ok(open) => {
                            eye = Some(open);
                            continue;
                        }
                        Err(fault) => Err(fault),
                    },
                    Some(eye) => eye.look(),
                };
                let failed = seen.is_err();
                // What nobody asked for is forgotten here.
                if !stop.load(Ordering::Acquire) && (wanted.swap(false, Ordering::AcqRel) || failed)
                {
                    tell(News(number, seen));
                }
                if failed {
                    break;
                }
            }
        });
        running
    }
}

// ---- Windows ------------------------------------------------------------------------------

/// The cameras that Windows knows.
pub struct Windows;

struct Device {
    source: IMFMediaSource,
    reader: IMFSourceReader,
    size: Size,
    stride: usize,
}

const PICTURES: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

impl From<windows::core::Error> for Fault {
    fn from(error: windows::core::Error) -> Self {
        if error.code() == E_ACCESSDENIED {
            Self::Forbidden
        } else {
            Self::Broken(error.message())
        }
    }
}

/// The "N" editions of Windows come without its media parts, and `build.rs` has them loaded on
/// first use only.
fn has_media() -> bool {
    // SAFETY: loading libraries of Windows, and starting them for this thread.
    unsafe {
        [w!("mfplat.dll"), w!("mfreadwrite.dll"), w!("mf.dll")]
            .into_iter()
            .all(|name| LoadLibraryW(name).is_ok())
            && CoInitializeEx(None, COINIT_MULTITHREADED).is_ok()
            && MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok()
    }
}

/// How well a size that the camera can do fits the wish. The smallest is taken. Too small is worse
/// than too large, and slower than 15 pictures a second is worse than both.
fn misfit(size: Size, a_second: f64, wish: Size) -> u64 {
    let area = |(width, height): Size| u64::from(width) * u64::from(height);
    let small = size.0 < wish.0 || size.1 < wish.1;
    let slow = a_second < 14.0;
    area(size).abs_diff(area(wish))
        + if small { 1 << 32 } else { 0 }
        + if slow { 1 << 40 } else { 0 }
}

fn two(value: u64) -> Size {
    ((value >> 32) as u32, value as u32)
}

impl Device {
    fn open(wish: Size) -> Result<Self, Fault> {
        // SAFETY: plain calls with values that outlive them. `list` is an array of `count` places
        // that Windows made, and is given back after each was taken out once.
        unsafe {
            let attributes = || -> windows::core::Result<IMFAttributes> {
                let mut made = None;
                MFCreateAttributes(&mut made, 1)?;
                made.ok_or(windows::core::Error::empty())
            };
            let kind = attributes()?;
            kind.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
            let (mut list, mut count): (*mut Option<IMFActivate>, u32) = (null_mut(), 0);
            MFEnumDeviceSources(&kind, &mut list, &mut count)?;
            let all: Vec<_> = (0..count as usize).map(|n| list.add(n).read()).collect();
            CoTaskMemFree(Some(list.cast()));
            let first = all.into_iter().flatten().next().ok_or(Fault::Missing)?;
            let source: IMFMediaSource = first.ActivateObject()?;
            Self::read(source.clone(), wish).inspect_err(|_| {
                let _ = source.Shutdown();
            })
        }
    }

    fn read(source: IMFMediaSource, wish: Size) -> Result<Self, Fault> {
        // SAFETY: as above.
        unsafe {
            let mut wishes = None;
            MFCreateAttributes(&mut wishes, 1)?;
            let wishes = wishes.ok_or(windows::core::Error::empty())?;
            wishes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromMediaSource(&source, &wishes)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(PICTURES, true)?;
            let mut best: Option<(u64, Size, IMFMediaType)> = None;
            for index in 0.. {
                let Ok(own) = reader.GetNativeMediaType(PICTURES, index) else {
                    break;
                };
                let Ok(size) = own.GetUINT64(&MF_MT_FRAME_SIZE).map(two) else {
                    continue;
                };
                let (many, seconds) = own.GetUINT64(&MF_MT_FRAME_RATE).map_or((30, 1), two);
                let a_second = f64::from(many) / f64::from(seconds.max(1));
                let misfit = misfit(size, a_second, wish);
                if best.as_ref().is_none_or(|(before, ..)| misfit < *before) {
                    best = Some((misfit, size, own));
                }
            }
            let (_, size, own) = best.ok_or(Fault::Broken("it has no pictures".into()))?;
            reader.SetCurrentMediaType(PICTURES, None, &own)?;
            let points = MFCreateMediaType()?;
            points.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            points.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            points.SetUINT64(
                &MF_MT_FRAME_SIZE,
                u64::from(size.0) << 32 | u64::from(size.1),
            )?;
            reader.SetCurrentMediaType(PICTURES, None, &points)?;
            let now = reader.GetCurrentMediaType(PICTURES)?;
            let size = now.GetUINT64(&MF_MT_FRAME_SIZE).map(two)?;
            let stride = now.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(size.0);
            Ok(Self {
                source,
                reader,
                size,
                stride: stride.max(size.0) as usize,
            })
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: a plain call. Without it, the light of the camera stays on for a while.
        let _ = unsafe { self.source.Shutdown() };
    }
}

/// Takes the points out of what Windows gives, whose lines can be longer than the picture and more.
fn cut(data: &[u8], (width, height): Size, stride: usize) -> Option<Picture> {
    // Two points share a color, so there is no half of them.
    let (width, height) = (width as usize & !1, height as usize & !1);
    let lines = data.len().checked_mul(2)? / 3 / stride.max(1);
    if width == 0 || height == 0 || stride < width || lines < height {
        return None;
    }
    let mut out = Vec::with_capacity(width * height * 3 / 2);
    let (lights, tints) = data.split_at_checked(lines * stride)?;
    for (part, count) in [(lights, height), (tints, height / 2)] {
        for line in 0..count {
            out.extend(part.get(line * stride..line * stride + width)?);
        }
    }
    Some(Picture {
        size: (width as u32, height as u32),
        data: out,
    })
}

impl Eye for Device {
    fn look(&mut self) -> Result<Picture, Fault> {
        loop {
            let (mut flags, mut sample) = (0, None);
            // SAFETY: the places live longer than the call.
            unsafe {
                self.reader.ReadSample(
                    PICTURES,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )?;
            }
            let over = MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0;
            if flags & over as u32 != 0 {
                return Err(Fault::Broken("it was taken away".into()));
            }
            // Between two pictures it can say that there is none.
            let Some(sample) = sample else { continue };
            // SAFETY: the bytes are read between `Lock` and `Unlock`, and as many as it said.
            unsafe {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut start, mut length) = (null_mut(), 0);
                buffer.Lock(&mut start, None, Some(&mut length))?;
                let data = std::slice::from_raw_parts(start, length as usize);
                let picture = cut(data, self.size, self.stride);
                buffer.Unlock()?;
                return picture.ok_or(Fault::Broken("its pictures have another form".into()));
            }
        }
    }
}

impl Cameras for Windows {
    fn open(&self, wish: Size) -> Result<Box<dyn Eye>, Fault> {
        if !has_media() {
            return Err(Fault::Missing);
        }
        Ok(Box::new(Device::open(wish)?))
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Receiver, channel};

    use windows::Win32::Media::MediaFoundation::{
        MF_OBJECT_TYPE, MF_RESOLUTION_MEDIASOURCE, MFCreateSourceResolver,
    };
    use windows::core::{HRESULT, HSTRING, Interface, PCWSTR};

    use super::*;

    /// Counts how many are on, and how often one was opened.
    #[derive(Default)]
    struct Made {
        on: Arc<AtomicUsize>,
        opened: AtomicUsize,
        wishes: Mutex<Vec<Size>>,
        fault: Option<Fault>,
    }

    struct Open(Arc<AtomicUsize>, Size);

    impl Drop for Open {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl Eye for Open {
        fn look(&mut self) -> Result<Picture, Fault> {
            std::thread::sleep(Duration::from_millis(2));
            Ok(Picture {
                size: self.1,
                data: vec![1; 6],
            })
        }
    }

    impl Cameras for Made {
        fn open(&self, wish: Size) -> Result<Box<dyn Eye>, Fault> {
            self.opened.fetch_add(1, Ordering::SeqCst);
            self.wishes.lock().unwrap().push(wish);
            if let Some(fault) = &self.fault {
                return Err(fault.clone());
            }
            self.on.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Open(self.on.clone(), wish)))
        }
    }

    type Asked = Gate<u8, &'static str>;

    fn who(number: u8) -> Page {
        Page {
            origin: "https://a.example".into(),
            number: number.to_string(),
        }
    }

    fn gate(made: Made) -> (Asked, Arc<Made>, Receiver<News>) {
        let (sender, news) = channel();
        let sender = Mutex::new(sender);
        let made = Arc::new(made);
        let tell: Tell = Arc::new(move |news| {
            let _ = sender.lock().unwrap().send(news);
        });
        (Gate::new(made.clone(), tell), made, news)
    }

    fn next(gate: &mut Asked, news: &Receiver<News>) -> Vec<(&'static str, Reply)> {
        gate.hear(news.recv_timeout(Duration::from_secs(5)).unwrap())
    }

    fn goes_off(made: &Made) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if made.on.load(Ordering::SeqCst) == 0 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    #[test]
    fn nothing_is_seen_before_the_user_says_yes() {
        let (mut gate, made, news) = gate(Made::default());
        gate.show(Some(1));
        assert_eq!(gate.ask(1, who(1), "a", USUAL, false), (vec![], true));
        // One question to the user is enough, and a page cannot pile them up.
        for more in ["b", "c", "d"] {
            assert_eq!(gate.ask(1, who(1), more, USUAL, false), (vec![], false));
        }
        assert_eq!(gate.ask(1, who(1), "e", USUAL, false), (vec!["e"], false));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(made.opened.load(Ordering::SeqCst), 0);
        assert_eq!(gate.answer(1, false), ["a", "b", "c", "d"]);
        // No means no until the page is left, without another question.
        assert_eq!(gate.ask(1, who(1), "f", USUAL, false), (vec!["f"], false));
        assert_eq!(gate.ask(1, who(1), "f", USUAL, true), (vec!["f"], false));
        assert_eq!(made.opened.load(Ordering::SeqCst), 0);
        gate.leave(1);
        // Asked while the next page was on its way. The answer does not count for that one.
        assert_eq!(gate.ask(1, who(1), "z", USUAL, false), (vec![], true));
        assert!(gate.shows(1, "https://a.example").is_empty());
        assert!(gate.begins(1).is_empty(), "it has just asked");
        assert!(gate.waits_for_user(1));
        assert_eq!(gate.shows(1, "https://b.example"), ["z"]);
        assert!(!gate.waits_for_user(1));
        // Neither does one for the same page before it was loaded again.
        assert_eq!(gate.ask(1, who(2), "y", USUAL, false), (vec![], true));
        assert_eq!(gate.ask(1, who(3), "x", USUAL, false), (vec!["y"], true));
        assert!(gate.answer(1, true).is_empty());
        assert_eq!(gate.ask(1, who(4), "w", USUAL, false), (vec!["x"], true));
        gate.leave(1);
        assert_eq!(gate.ask(1, who(1), "g", USUAL, false), (vec![], true));
        assert!(gate.answer(1, true).is_empty());
        let seen = next(&mut gate, &news);
        assert!(matches!(&seen[..], [("g", Reply::Picture(_))]), "{seen:?}");
        assert_eq!(gate.on(), Some(1));
        // Each question gets one picture, and nothing comes without one.
        std::thread::sleep(Duration::from_millis(30));
        assert!(news.try_recv().is_err());
    }

    #[test]
    fn only_the_tab_in_front_sees_something() {
        let (mut gate, made, news) = gate(Made::default());
        gate.show(Some(1));
        gate.ask(1, who(1), "a", USUAL, true);
        next(&mut gate, &news);
        gate.show(Some(2));
        assert!(goes_off(&made) && gate.on().is_none());
        // It waits, and goes on when the user comes back.
        gate.ask(1, who(1), "b", USUAL, true);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(made.opened.load(Ordering::SeqCst), 1);
        gate.show(Some(1));
        let seen = next(&mut gate, &news);
        assert!(matches!(&seen[..], [("b", Reply::Picture(_))]), "{seen:?}");
        // Minimized or in full screen, where the sign cannot be seen.
        gate.show(None);
        assert!(goes_off(&made));
    }

    #[test]
    fn it_goes_off_when_the_user_or_the_page_wants_no_more() {
        let (mut gate, made, news) = gate(Made::default());
        gate.show(Some(1));
        gate.ask(1, who(1), "a", USUAL, true);
        next(&mut gate, &news);
        gate.ask(1, who(1), "b", USUAL, true);
        // The user. Also a site that is always allowed cannot begin again.
        assert_eq!(gate.stop(1), ["b"]);
        assert!(goes_off(&made));
        assert_eq!(gate.ask(1, who(1), "c", USUAL, true), (vec!["c"], false));
        // What the camera saw at the last moment goes to nobody.
        while let Ok(late) = news.try_recv() {
            assert!(gate.hear(late).is_empty());
        }
        // The page, which can begin again.
        gate.leave(1);
        gate.ask(1, who(1), "d", USUAL, true);
        next(&mut gate, &news);
        gate.pause(1);
        gate.rest(Instant::now());
        assert!(gate.on().is_none() && goes_off(&made));
        assert_eq!(gate.ask(1, who(1), "e", USUAL, true), (vec![], false));
        // The picture on its way still comes, and a page that begins again at once is not refused.
        gate.pause(1);
        assert_eq!(gate.ask(1, who(1), "f", USUAL, true), (vec![], false));
        gate.pause(1);
        gate.rest(Instant::now());
        let seen = next(&mut gate, &news);
        assert!(
            matches!(
                &seen[..],
                [("e", Reply::Picture(_)), ("f", Reply::Picture(_))]
            ),
            "{seen:?}"
        );
        gate.rest(Instant::now());
        assert!(gate.on().is_none() && goes_off(&made));
        gate.ask(1, who(1), "g", USUAL, true);
        next(&mut gate, &news);
        // A page that hangs asks no more.
        let now = Instant::now();
        assert!(gate.rests_at().is_some_and(|at| at > now));
        gate.rest(now);
        assert_eq!(gate.on(), Some(1));
        gate.rest(now + REST * 2);
        assert_eq!(gate.rests_at(), None);
        assert!(goes_off(&made) && gate.on().is_none());
    }

    #[test]
    fn a_page_hears_why_there_is_no_picture() {
        for fault in [Fault::Missing, Fault::Forbidden] {
            let (mut gate, made, news) = gate(Made {
                fault: Some(fault.clone()),
                ..Made::default()
            });
            gate.show(Some(1));
            gate.ask(1, who(1), "a", USUAL, true);
            assert_eq!(next(&mut gate, &news), [("a", Reply::Failed(fault))]);
            assert!(gate.on().is_none());
            assert_eq!(made.on.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn sizes_stay_within_reason() {
        assert_eq!(sensible((None, None)), USUAL);
        assert_eq!(sensible((Some(1280), None)), (1280, 960));
        assert_eq!(sensible((Some(u32::MAX), Some(0))), (1920, 120));
        // The camera does the smallest that is large enough.
        let sizes = [(320, 240), (640, 480), (1280, 720), (1920, 1080)];
        let best = |wish| {
            let by = |size: &&Size| misfit(**size, 30.0, wish);
            *sizes.iter().min_by_key(by).unwrap()
        };
        assert_eq!(best((640, 480)), (640, 480));
        assert_eq!(best((800, 600)), (1280, 720));
        assert_eq!(best((4000, 3000)), (1920, 1080));
        assert!(misfit((1920, 1080), 5.0, (1920, 1080)) > misfit((320, 240), 30.0, (1920, 1080)));
        // Two wishes of one page: the larger one, with a new start.
        let (mut gate, made, news) = gate(Made::default());
        gate.show(Some(1));
        gate.ask(1, who(1), "a", (320, 240), true);
        next(&mut gate, &news);
        gate.ask(1, who(1), "b", (1280, 720), true);
        gate.ask(1, who(1), "c", (320, 240), true);
        while next(&mut gate, &news).is_empty() {}
        assert_eq!(*made.wishes.lock().unwrap(), [(320, 240), (1280, 720)]);
    }

    #[test]
    fn a_picture_is_cut_out_of_its_lines() {
        // 4 x 2 points in lines of 6, with one line more than the picture has.
        let mut data = Vec::new();
        for line in 0..4_u8 {
            data.extend([line * 10, 1, 2, 3, 99, 99]);
        }
        data.extend([[50, 51, 52, 53, 99, 99], [0; 6]].concat());
        let picture = cut(&data, (4, 2), 6).unwrap();
        assert_eq!(picture.size, (4, 2));
        assert_eq!(picture.data, [0, 1, 2, 3, 10, 1, 2, 3, 50, 51, 52, 53]);
        let bytes = picture.into_bytes();
        assert_eq!(bytes[..8], [4, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(bytes.len(), 8 + 12);
        for (data, size, stride) in [
            (&data[..10], (4, 2), 6),
            (&data[..], (8, 2), 6),
            (&data[..], (4, 9), 6),
            (&data[..], (0, 0), 0),
        ] {
            assert_eq!(cut(data, size, stride), None);
        }
    }
    /// Everything that a real camera needs too, except finding and turning it on.
    #[test]
    fn a_film_in_place_of_a_camera_is_seen() {
        type Create = unsafe extern "system" fn(
            *mut c_void,
            PCWSTR,
            u32,
            *mut c_void,
            *mut MF_OBJECT_TYPE,
            *mut *mut c_void,
        ) -> HRESULT;
        assert!(has_media());
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "\\tests\\media\\clip.mp4");
        let open = || {
            // SAFETY: `CreateObjectFromURL` is the first function of its own in the table of
            // IMFSourceResolver (mfidl.h). `windows` leaves it out for an argument that is not used
            // here. All values outlive the calls, and the object it gives is owned here.
            unsafe {
                let resolver = MFCreateSourceResolver().unwrap();
                let table = *resolver.as_raw().cast::<*const Create>();
                let (mut kind, mut made) = (MF_OBJECT_TYPE::default(), null_mut());
                let media_source = MF_RESOLUTION_MEDIASOURCE.0 as u32;
                (*table.add(3))(
                    resolver.as_raw(),
                    PCWSTR(HSTRING::from(file).as_ptr()),
                    media_source,
                    null_mut(),
                    &mut kind,
                    &mut made,
                )
                .ok()
                .unwrap();
                let made = windows::core::IUnknown::from_raw(made);
                made.cast::<IMFMediaSource>().unwrap()
            }
        };
        let mut eye = Device::read(open(), USUAL).unwrap();
        let first = eye.look().unwrap();
        assert_eq!((first.size, first.data.len()), ((64, 64), 64 * 64 * 3 / 2));
        assert!(aegis_pieces::live::Look::read(first.clone().into_bytes()).is_some());
        let mut count = 1;
        // It ends like a camera that is pulled out.
        let end = loop {
            match eye.look() {
                Ok(_) => count += 1,
                Err(end) => break end,
            }
        };
        assert_eq!(count, 30);
        assert_eq!(end, Fault::Broken("it was taken away".into()));
        drop(eye);
        // Windows says what is wrong with a camera that is off already.
        let source = open();
        // SAFETY: a plain call.
        unsafe { source.Shutdown() }.unwrap();
        assert!(matches!(Device::read(source, USUAL), Err(Fault::Broken(_))));
    }
    /// Turns on the real camera for about ten seconds, so ask its owner first. It counts pictures and
    /// keeps none: `cargo test --release --lib a_real_camera -- --ignored --nocapture`.
    #[test]
    #[ignore = "turns on the real camera"]
    fn a_real_camera_gives_pictures() {
        for wish in [USUAL, (1280, 720)] {
            let begin = Instant::now();
            let mut eye = Windows.open(wish).unwrap();
            let size = eye.look().unwrap().size;
            let (first, mut count, mut longest) = (begin.elapsed(), 0, Duration::ZERO);
            let (since, mut last) = (Instant::now(), Instant::now());
            while since.elapsed() < Duration::from_secs(3) {
                assert_eq!(eye.look().unwrap().size, size);
                longest = longest.max(last.elapsed());
                last = Instant::now();
                count += 1;
            }
            let speed = f64::from(count) / since.elapsed().as_secs_f64();
            let end = Instant::now();
            drop(eye);
            println!(
                "wish {wish:?}: {size:?}, first after {first:?}, {speed:.1} a second, longest wait {longest:?}, off after {:?}",
                end.elapsed()
            );
            assert!(speed > 4.0, "{speed}");
        }
    }
}
