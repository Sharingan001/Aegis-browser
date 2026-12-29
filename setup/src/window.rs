//! The window of the installer and of the uninstaller: a question, the work, the result.
//! It is made of Windows' own controls, so the keyboard, screen readers and high contrast work.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontW,
    CreateSolidBrush, DEFAULT_CHARSET, DeleteObject, EndPaint, FONT_QUALITY, FW_NORMAL,
    FW_SEMIBOLD, FillRect, GetMonitorInfoW, GetSysColor, GetSysColorBrush, HDC, HFONT,
    InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
    SYS_COLOR_INDEX, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BST_CHECKED, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, PBM_SETBARCOLOR, PBM_SETPOS, PBS_SMOOTH, SetWindowTheme,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, CW_USEDEFAULT, CreateWindowExW,
    DI_NORMAL, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx,
    GWL_EXSTYLE, GetMessageW, HICON, HMENU, ICON_BIG, ICON_SMALL, IDC_ARROW, IDCANCEL, IDOK, IDYES,
    IMAGE_ICON, IsDialogMessageW, LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MB_DEFBUTTON2,
    MB_ICONWARNING, MB_YESNO, MSG, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW,
    SW_HIDE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_PAINT, WM_SETFONT, WM_SETICON, WNDCLASSW,
    WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_EX_CONTROLPARENT, WS_MINIMIZEBOX, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

/// What the work says while it runs.
pub enum News {
    Percent(u32),
    /// Aegis is open. The work asks again a little later.
    StillOpen,
    /// From here on, something is changed.
    Begin,
}

/// Takes the news, and says whether to go on.
pub type Report<'a> = &'a dyn Fn(News) -> bool;

pub struct Page {
    pub title: String,
    pub text: String,
    /// At most two boxes, and whether they are ticked at first.
    pub boxes: Vec<(&'static str, bool)>,
    pub button: &'static str,
    /// Asked once more if the first box is ticked.
    pub sure: Option<String>,
}

/// These get the boxes, ticked or not, of the page that the user left.
type Work = dyn Fn(&[bool], Report) -> Result<(), String> + Send + Sync;
type Last = dyn Fn(&[bool]) -> Option<Page>;
type Finish = dyn Fn(&[bool]) -> Result<(), String>;

pub struct Job {
    pub caption: String,
    /// Beside the logo: the version and the maker.
    pub about: String,
    /// Without a question, the work starts at once.
    pub ask: Option<Page>,
    pub working: &'static str,
    pub work: Arc<Work>,
    /// Without a last page, the window closes by itself.
    pub done: Box<Last>,
    /// Runs when the user leaves the last page with its button.
    pub finish: Box<Finish>,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Ask,
    /// The work waits for Aegis to close. Nothing is changed yet.
    Waiting,
    Work,
    Done,
    Failed,
}

pub const FIRST_BOX: i32 = 10;
const NEWS: u32 = WM_APP;
const RESULT: u32 = WM_APP + 1;
const STILL_OPEN: usize = usize::MAX;
const BEGUN: u8 = 1;
const CANCELLED: u8 = 2;

/// Sizes at 96 dots per inch.
const WIDTH: i32 = 520;
const HEIGHT: i32 = 376;
const HEADER: i32 = 96;
const FOOTER: i32 = 60;
const EDGE: i32 = 28;
/// The darkest color of the logo. The name and the version are readable on it.
const DARK: COLORREF = COLORREF(0x0019_0f0b);
/// The button that Aegis recommends (`src/theme.rs`).
const BLUE: COLORREF = COLORREF(0x008b_6133);
const NAME: COLORREF = COLORREF(0x00fb_faf9);
const ABOUT: COLORREF = COLORREF(0x00b8_a394);

struct Fonts {
    name: HFONT,
    title: HFONT,
    text: HFONT,
    logo: HICON,
}

struct Window {
    handle: HWND,
    title: HWND,
    text: HWND,
    boxes: [HWND; 2],
    bar: HWND,
    go: HWND,
    cancel: HWND,
    fonts: RefCell<Option<Fonts>>,
    job: Job,
    step: Cell<Step>,
    /// How many boxes the page has.
    shown: Cell<usize>,
    chosen: RefCell<Vec<bool>>,
    /// Whether the work has begun or was cancelled. Only one of them can happen.
    decided: Arc<AtomicU8>,
    failed: Cell<bool>,
}

thread_local! {
    static WINDOW: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
}

/// Says whether nothing was decided before.
fn decide(about: &AtomicU8, what: u8) -> bool {
    let before = about.compare_exchange(0, what, Ordering::SeqCst, Ordering::SeqCst);
    before.is_ok()
}

fn module() -> HINSTANCE {
    // SAFETY: asks for the running program, which is always there.
    unsafe { GetModuleHandleW(None) }.map_or_else(|_| HINSTANCE::default(), Into::into)
}

/// Shows the job until the user closes it. Says whether nothing failed.
pub fn show(job: Job) -> windows::core::Result<bool> {
    // SAFETY: plain Win32 calls on this thread. Every string outlives its call, and handles
    // are used only while the window lives.
    unsafe {
        // Fails if it was set before, which changes nothing.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        });
        let class = w!("AegisSetup");
        // Fails if the class is there already, which is just as good.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(receive),
            hInstance: module(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: class,
            ..Default::default()
        });
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let handle = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class,
            &HSTRING::from(&job.caption),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(module()),
            None,
        )?;
        let part = |class: PCWSTR, style: u32, id: i32| {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                None,
                WS_CHILD | WINDOW_STYLE(style),
                0,
                0,
                0,
                0,
                Some(handle),
                Some(HMENU(id as usize as *mut _)),
                Some(module()),
                None,
            )
        };
        const NO_PREFIX: u32 = 0x80;
        let tab = WS_TABSTOP.0;
        let window = Rc::new(Window {
            handle,
            title: part(w!("STATIC"), NO_PREFIX | WS_VISIBLE.0, -1)?,
            text: part(w!("STATIC"), NO_PREFIX | WS_VISIBLE.0, -1)?,
            boxes: [
                part(w!("BUTTON"), BS_AUTOCHECKBOX as u32 | tab, FIRST_BOX)?,
                part(w!("BUTTON"), BS_AUTOCHECKBOX as u32 | tab, FIRST_BOX + 1)?,
            ],
            bar: part(w!("msctls_progress32"), PBS_SMOOTH, -1)?,
            go: part(w!("BUTTON"), BS_DEFPUSHBUTTON as u32 | tab, IDOK.0)?,
            cancel: part(w!("BUTTON"), tab, IDCANCEL.0)?,
            fonts: RefCell::new(None),
            job,
            step: Cell::new(Step::Ask),
            shown: Cell::new(0),
            chosen: RefCell::default(),
            decided: Arc::default(),
            failed: Cell::new(false),
        });
        // Windows' own bar is green. Only a plain one takes a color, and it has a sunken edge.
        let _ = SetWindowTheme(window.bar, w!(""), w!(""));
        SetWindowLongPtrW(window.bar, GWL_EXSTYLE, 0);
        let blue = LPARAM(BLUE.0 as isize);
        SendMessageW(window.bar, PBM_SETBARCOLOR, None, Some(blue));
        WINDOW.set(Some(window.clone()));
        window.centre();
        window.dress();
        window.layout();
        match &window.job.ask {
            Some(page) => window.open(page, Step::Ask),
            None => window.work(),
        }
        let _ = ShowWindow(handle, SW_SHOW);
        let _ = SetForegroundWindow(handle);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if !IsDialogMessageW(handle, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        WINDOW.set(None);
        window.forget_fonts();
        Ok(!window.failed.get())
    }
}

extern "system" fn receive(handle: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let window = WINDOW.with_borrow(Clone::clone);
    let answer = window
        .filter(|window| window.handle == handle)
        .and_then(|window| window.receive(message, w, l));
    // SAFETY: passes on what Windows sent.
    answer.unwrap_or_else(|| unsafe { DefWindowProcW(handle, message, w, l) })
}

impl Window {
    fn receive(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND if w.0 & 0xffff == IDOK.0 as usize => self.go(),
            WM_COMMAND if w.0 & 0xffff == IDCANCEL.0 as usize => self.leave(),
            WM_COMMAND => return None,
            WM_CLOSE => self.leave(),
            NEWS if w.0 == STILL_OPEN => self.wait(),
            NEWS => self.go_on(w.0),
            RESULT => {
                // SAFETY: `work` made this pointer for this message, which arrives once.
                let result = unsafe { Box::from_raw(l.0 as *mut Result<(), String>) };
                self.end(*result);
            }
            WM_PAINT => self.paint(),
            WM_CTLCOLORSTATIC => {
                // SAFETY: Windows lends this device context for the message.
                unsafe {
                    let to = HDC(w.0 as *mut _);
                    SetTextColor(to, system(COLOR_WINDOWTEXT));
                    SetBkColor(to, system(COLOR_WINDOW));
                    return Some(LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize));
                }
            }
            WM_DPICHANGED => {
                // SAFETY: Windows sends a rectangle with this message.
                unsafe {
                    let to = *(l.0 as *const RECT);
                    self.place(self.handle, to);
                    self.dress();
                    self.layout();
                    let _ = InvalidateRect(Some(self.handle), None, true);
                }
            }
            // SAFETY: ends the loop of this thread.
            WM_DESTROY => unsafe { PostQuitMessage(0) },
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// The button that goes on.
    fn go(&self) {
        match self.step.get() {
            Step::Ask => {
                let ticked = self.ticked();
                let sure = self.job.ask.as_ref().and_then(|page| page.sure.as_ref());
                if let Some(question) = sure.filter(|_| ticked.first() == Some(&true)) {
                    let kind = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2;
                    let (question, caption) = (question.into(), (&self.job.caption).into());
                    // SAFETY: both strings outlive the call.
                    let answer = unsafe {
                        let (question, caption): (HSTRING, HSTRING) = (question, caption);
                        MessageBoxW(Some(self.handle), &question, &caption, kind)
                    };
                    if answer != IDYES {
                        return;
                    }
                }
                *self.chosen.borrow_mut() = ticked;
                self.work();
            }
            Step::Done => match (self.job.finish)(&self.ticked()) {
                Ok(()) => self.close(),
                Err(e) => self.fail(&e),
            },
            Step::Failed => self.close(),
            Step::Waiting | Step::Work => (),
        }
    }

    /// Cancel, Escape and the cross. Work that has begun is finished first.
    fn leave(&self) {
        match self.step.get() {
            Step::Waiting => {
                if decide(&self.decided, CANCELLED) {
                    self.close();
                }
            }
            Step::Work => (),
            Step::Ask | Step::Done | Step::Failed => self.close(),
        }
    }

    fn close(&self) {
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { DestroyWindow(self.handle) };
    }

    fn work(&self) {
        self.go_on(0);
        let (work, decided) = (self.job.work.clone(), self.decided.clone());
        let (chosen, window) = (self.chosen.borrow().clone(), self.handle.0 as isize);
        std::thread::spawn(move || {
            let window = HWND(window as *mut _);
            let report = |news| {
                let value = match news {
                    News::Percent(value) => value as usize,
                    News::StillOpen => STILL_OPEN,
                    News::Begin => return decide(&decided, BEGUN),
                };
                // SAFETY: a message without pointers. It fails if the window is gone.
                let there = unsafe { PostMessageW(Some(window), NEWS, WPARAM(value), LPARAM(0)) };
                there.is_ok() && decided.load(Ordering::SeqCst) != CANCELLED
            };
            let result = Box::into_raw(Box::new(work(&chosen, &report)));
            // SAFETY: `receive` takes the pointer back. Without a window, it is dropped here.
            unsafe {
                let sent = PostMessageW(Some(window), RESULT, WPARAM(0), LPARAM(result as isize));
                if sent.is_err() {
                    drop(Box::from_raw(result));
                }
            }
        });
    }

    fn wait(&self) {
        if self.step.replace(Step::Waiting) != Step::Waiting {
            self.write(
                self.text,
                "Close all Aegis windows. Then this goes on by itself.",
            );
            self.enable(self.cancel, true);
            self.focus(self.cancel);
        }
    }

    fn go_on(&self, percent: usize) {
        if self.step.replace(Step::Work) != Step::Work {
            self.write(self.title, self.job.working);
            self.write(self.text, "This takes a few seconds.");
            for part in self.boxes {
                self.show(part, false);
            }
            self.show(self.bar, true);
            self.show(self.go, false);
            self.show(self.cancel, true);
            self.write(self.cancel, "Cancel");
            self.enable(self.cancel, false);
            self.layout();
        }
        // SAFETY: a message with a number only.
        unsafe { SendMessageW(self.bar, PBM_SETPOS, Some(WPARAM(percent)), None) };
    }

    fn end(&self, result: Result<(), String>) {
        if let Err(e) = result {
            return self.fail(&e);
        }
        let chosen = self.chosen.borrow().clone();
        match (self.job.done)(&chosen) {
            Some(page) => self.open(&page, Step::Done),
            None => match (self.job.finish)(&[]) {
                Ok(()) => self.close(),
                Err(e) => self.fail(&e),
            },
        }
    }

    fn fail(&self, error: &str) {
        self.failed.set(true);
        let page = Page {
            title: "This did not work".into(),
            text: error.into(),
            boxes: Vec::new(),
            button: "Close",
            sure: None,
        };
        self.open(&page, Step::Failed);
    }

    fn open(&self, page: &Page, step: Step) {
        self.step.set(step);
        self.shown.set(page.boxes.len());
        self.layout();
        self.write(self.title, &page.title);
        self.write(self.text, &page.text);
        self.show(self.bar, false);
        for (i, part) in self.boxes.into_iter().enumerate() {
            if let Some((label, ticked)) = page.boxes.get(i) {
                self.write(part, label);
                // SAFETY: a message with a number only.
                unsafe {
                    SendMessageW(part, BM_SETCHECK, Some(WPARAM(usize::from(*ticked))), None)
                };
            }
            self.show(part, i < page.boxes.len());
        }
        self.write(self.go, page.button);
        self.show(self.go, true);
        self.write(self.cancel, "Cancel");
        self.enable(self.cancel, true);
        self.show(self.cancel, step == Step::Ask);
        self.focus(self.go);
    }

    fn ticked(&self) -> Vec<bool> {
        self.boxes[..self.shown.get()]
            .iter()
            // SAFETY: a message without data.
            .map(|part| unsafe { SendMessageW(*part, BM_GETCHECK, None, None) }.0)
            .map(|state| state == BST_CHECKED.0 as isize)
            .collect()
    }

    fn write(&self, part: HWND, text: &str) {
        // SAFETY: the string outlives the call.
        let _ = unsafe { SetWindowTextW(part, &HSTRING::from(text)) };
    }

    fn show(&self, part: HWND, visible: bool) {
        // SAFETY: the part belongs to this window.
        let _ = unsafe { ShowWindow(part, if visible { SW_SHOW } else { SW_HIDE }) };
    }

    fn enable(&self, part: HWND, enabled: bool) {
        // SAFETY: as above.
        let _ = unsafe { EnableWindow(part, enabled) };
    }

    fn focus(&self, part: HWND) {
        // SAFETY: as above.
        let _ = unsafe { SetFocus(Some(part)) };
    }

    fn scaled(&self, size: i32) -> i32 {
        // SAFETY: the window lives.
        size * unsafe { GetDpiForWindow(self.handle) }.max(96) as i32 / 96
    }

    fn place(&self, part: HWND, to: RECT) {
        let (width, height) = (to.right - to.left, to.bottom - to.top);
        let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        // SAFETY: the part belongs to this window.
        let _ = unsafe { SetWindowPos(part, None, to.left, to.top, width, height, how) };
    }

    /// In the middle of the screen it opens on.
    fn centre(&self) {
        let mut size = RECT {
            right: self.scaled(WIDTH),
            bottom: self.scaled(HEIGHT),
            ..RECT::default()
        };
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: both structures live through the calls.
        unsafe {
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let dpi = GetDpiForWindow(self.handle);
            let _ = AdjustWindowRectExForDpi(&mut size, style, false, WS_EX_CONTROLPARENT, dpi);
            let monitor = MonitorFromWindow(self.handle, MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(monitor, &mut screen);
        }
        let (width, height, room) = (
            size.right - size.left,
            size.bottom - size.top,
            screen.rcWork,
        );
        let corner = POINT {
            x: room.left + (room.right - room.left - width) / 2,
            y: room.top + (room.bottom - room.top - height) / 2,
        };
        self.place(
            self.handle,
            RECT {
                left: corner.x,
                top: corner.y,
                right: corner.x + width,
                bottom: corner.y + height,
            },
        );
    }

    /// Puts every part in its place.
    fn layout(&self) {
        let button = WIDTH - EDGE - 108;
        let foot = HEIGHT - FOOTER + 14;
        // Alone, Cancel stands at the edge.
        let alone = matches!(self.step.get(), Step::Waiting | Step::Work);
        let cancel = if alone { button } else { button - 116 };
        for (part, x, y, width, height) in [
            (self.title, EDGE, 118, WIDTH - 2 * EDGE, 28),
            (self.text, EDGE, 150, WIDTH - 2 * EDGE, 76),
            (self.boxes[0], EDGE, 236, WIDTH - 2 * EDGE, 26),
            (self.boxes[1], EDGE, 266, WIDTH - 2 * EDGE, 26),
            (self.bar, EDGE, 240, WIDTH - 2 * EDGE, 6),
            (self.go, button, foot, 108, 32),
            (self.cancel, cancel, foot, 108, 32),
        ] {
            let [left, top, right, bottom] =
                [x, y, x + width, y + height].map(|size| self.scaled(size));
            #[rustfmt::skip]
            self.place(part, RECT { left, top, right, bottom });
        }
    }

    /// Fonts and the logo in the size that the screen asks for.
    fn dress(&self) {
        let font = |size: i32, weight: u32| {
            // SAFETY: the name outlives the call.
            unsafe {
                CreateFontW(
                    -self.scaled(size),
                    0,
                    0,
                    0,
                    weight as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    Default::default(),
                    Default::default(),
                    FONT_QUALITY(5),
                    0,
                    w!("Segoe UI"),
                )
            }
        };
        let icon = |size: i32| {
            let size = self.scaled(size);
            // The first icon of this program. SAFETY: its number is no pointer.
            let name = PCWSTR(std::ptr::without_provenance(1));
            unsafe {
                LoadImageW(
                    Some(module()),
                    name,
                    IMAGE_ICON,
                    size,
                    size,
                    LR_DEFAULTCOLOR,
                )
            }
            .map_or_else(|_| HICON::default(), |found| HICON(found.0))
        };
        self.forget_fonts();
        let fonts = Fonts {
            name: font(22, FW_SEMIBOLD.0),
            title: font(19, FW_SEMIBOLD.0),
            text: font(14, FW_NORMAL.0),
            logo: icon(60),
        };
        let texts = [
            self.text,
            self.boxes[0],
            self.boxes[1],
            self.go,
            self.cancel,
        ];
        let texts = texts.map(|part| (part, fonts.text));
        for (part, font) in texts.into_iter().chain([(self.title, fonts.title)]) {
            // SAFETY: the font lives until the next layout.
            unsafe {
                SendMessageW(
                    part,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                )
            };
        }
        for kind in [ICON_BIG, ICON_SMALL] {
            let icon = Some(LPARAM(fonts.logo.0 as isize));
            // SAFETY: as above.
            unsafe { SendMessageW(self.handle, WM_SETICON, Some(WPARAM(kind as usize)), icon) };
        }
        *self.fonts.borrow_mut() = Some(fonts);
    }

    fn forget_fonts(&self) {
        if let Some(old) = self.fonts.take() {
            // SAFETY: this window made them, and nothing draws at this moment.
            unsafe {
                for font in [old.name, old.title, old.text] {
                    let _ = DeleteObject(font.into());
                }
                let _ = DestroyIcon(old.logo);
            }
        }
    }

    fn paint(&self) {
        let fonts = self.fonts.borrow();
        let Some(fonts) = &*fonts else { return };
        let area = |top: i32, bottom: i32| RECT {
            left: 0,
            top: self.scaled(top),
            right: self.scaled(WIDTH) + 1,
            bottom: self.scaled(bottom) + 1,
        };
        // SAFETY: draws between the two calls that Windows asks for, with objects that live.
        unsafe {
            let mut state = PAINTSTRUCT::default();
            let to = BeginPaint(self.handle, &mut state);
            let dark = CreateSolidBrush(DARK);
            FillRect(to, &area(0, HEADER), dark);
            let _ = DeleteObject(dark.into());
            FillRect(
                to,
                &area(HEIGHT - FOOTER, HEIGHT),
                GetSysColorBrush(COLOR_BTNFACE),
            );
            let logo = self.scaled(60);
            let (left, top) = (self.scaled(EDGE - 4), self.scaled((HEADER - 60) / 2));
            let _ = DrawIconEx(to, left, top, fonts.logo, logo, logo, 0, None, DI_NORMAL);
            SetBkMode(to, TRANSPARENT);
            let before = SelectObject(to, fonts.name.into());
            for (font, color, x, y, text) in [
                (fonts.name, NAME, 100, 22, "Aegis"),
                (fonts.text, ABOUT, 101, 52, self.job.about.as_str()),
                (
                    fonts.text,
                    system(COLOR_BTNTEXT),
                    EDGE,
                    HEIGHT - FOOTER + 21,
                    "Free software, MPL 2.0",
                ),
            ] {
                SelectObject(to, font.into());
                SetTextColor(to, color);
                let _ = TextOutW(to, self.scaled(x), self.scaled(y), &HSTRING::from(text));
            }
            SelectObject(to, before);
            let _ = EndPaint(self.handle, &state);
        }
    }
}

fn system(color: SYS_COLOR_INDEX) -> COLORREF {
    // SAFETY: only reads a number.
    COLORREF(unsafe { GetSysColor(color) })
}
