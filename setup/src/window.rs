//! The Setup Wizard, in the form that people know from MSI packages: a white first and last
//! page with the logo, pages with a banner between them, and Back, Next and Cancel, which never
//! move. Places and sizes are those of the dialogs of the WiX Toolset (D-073). Everything is one
//! of Windows' own controls, so the keyboard, screen readers and high contrast work.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BF_TOP, BeginPaint, BeginPath, COLOR_BTNFACE, COLOR_WINDOW, COLOR_WINDOWTEXT, CloseFigure,
    CreateCompatibleBitmap, CreateCompatibleDC, CreateFontIndirectW, CreatePen, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawEdge, EDGE_ETCHED, EndPaint, EndPath, FW_BOLD, FillRect,
    GetMonitorInfoW, GetSysColor, GetSysColorBrush, HALFTONE, HDC, HFONT, InvalidateRect, LineTo,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, MoveToEx, PAINTSTRUCT, PS_SOLID,
    PolyBezierTo, SRCCOPY, SYS_COLOR_INDEX, SelectObject, SetBkColor, SetStretchBltMode,
    SetTextColor, StretchBlt, StrokeAndFillPath,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BST_CHECKED, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, PBM_SETPOS,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    SetProcessDpiAwarenessContext, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

/// What the work says while it runs.
pub enum News {
    Percent(u32),
    /// Aegis is open. The work asks again a little later.
    StillOpen,
    /// Asks whether the user agreed that Aegis is closed.
    MayClose,
    /// From here on, something is changed, and cancelling is no longer possible.
    Begin,
    Doing(Task),
}

#[derive(Clone, Copy)]
pub enum Task {
    Unpack,
    Copy,
    Register,
    Shortcuts,
    Remove,
    Data,
}

impl Task {
    const ALL: [(Self, &str); 6] = [
        (Self::Unpack, "Unpacking files"),
        (Self::Copy, "Copying new files"),
        (Self::Register, "Registering Aegis with Windows"),
        (Self::Shortcuts, "Creating shortcuts"),
        (Self::Remove, "Removing files"),
        (Self::Data, "Deleting your data"),
    ];
}

/// Takes the news, and says whether to go on.
pub type Report<'a> = &'a dyn Fn(News) -> bool;

/// What can be ticked.
#[derive(Clone, Copy, Debug)]
pub enum Choice {
    Accept,
    StartMenu,
    Desktop,
    Launch,
    Wipe,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Choices([bool; 5]);

impl Choices {
    pub fn with(mut self, choice: Choice) -> Self {
        self.0[choice as usize] = true;
        self
    }

    pub fn has(self, choice: Choice) -> bool {
        self.0[choice as usize]
    }
}

/// Left, top, width and height in the units of Windows Installer: 72 to an inch.
pub type Place = [i32; 4];

pub enum Part {
    Text(Place, String),
    Tick(Place, Choice, &'static str),
    /// Can be read and copied, but not changed.
    Field(Place, String),
    /// Long text with a scroll bar.
    Scroll(Place, String),
}

pub struct Page {
    /// White, with the logo at the left: the first and the last page.
    outer: bool,
    title: String,
    pub text: String,
    pub parts: Vec<Part>,
    /// The button that goes on.
    next: &'static str,
    /// It cannot be used before this is ticked.
    pub needs: Option<Choice>,
}

impl Page {
    pub fn outer(title: &str, text: String, next: &'static str) -> Self {
        Self {
            outer: true,
            title: title.into(),
            text,
            parts: Vec::new(),
            next,
            needs: None,
        }
    }

    /// The text stands in the banner, below the title.
    pub fn inner(title: &str, text: &str, next: &'static str) -> Self {
        Self {
            outer: false,
            ..Self::outer(title, text.into(), next)
        }
    }

    /// The title and the text, where they stand.
    fn heading(&self) -> Vec<(&str, Place, Look)> {
        let (title, text) = (self.title.as_str(), self.text.as_str());
        if self.outer {
            vec![
                (title, [135, 20, 220, 50], Look::Large),
                (text, [135, 80, 220, 70], Look::Text),
            ]
        } else if text.is_empty() {
            vec![(title, [15, 15, 290, 15], Look::Bold)]
        } else {
            vec![
                (title, [15, 6, 290, 15], Look::Bold),
                (text, [25, 23, 290, 15], Look::Text),
            ]
        }
    }

    /// The texts that do not fit into their places on a screen with `dpi` dots per inch.
    #[cfg(test)]
    pub fn cut_off(&self, dpi: i32) -> Vec<String> {
        use windows::Win32::Graphics::Gdi::{DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, DrawTextW};
        let mut texts = self.heading();
        for part in &self.parts {
            match part {
                Part::Text(place, text) | Part::Field(place, text) => {
                    texts.push((text, *place, Look::Text));
                }
                Part::Tick([x, y, width, height], _, label) => {
                    // Beside the box itself.
                    texts.push((label, [*x, *y, width - 14, *height], Look::Text));
                }
                Part::Scroll(..) => (),
            }
        }
        let fonts = fonts_for(dpi);
        let cut = |(text, [_, _, width, height], look): &(&str, Place, Look)| {
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let (width, height) = (pixels(*width, dpi), pixels(*height, dpi));
            let mut needs = RECT {
                right: width,
                ..RECT::default()
            };
            // SAFETY: only measures, with a font and a text that live.
            unsafe {
                let on = CreateCompatibleDC(None);
                let before = SelectObject(on, fonts.of(*look).into());
                let how = DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX;
                DrawTextW(on, &mut wide, &mut needs, how);
                SelectObject(on, before);
                let _ = DeleteDC(on);
            }
            needs.right > width || needs.bottom > height
        };
        let found = texts.iter().filter(|text| cut(text));
        let found = found.map(|(text, ..)| (*text).to_owned()).collect();
        drop_fonts(Some(fonts));
        found
    }
}

type Questions = dyn Fn(usize, Choices) -> Option<Page>;
type Work = dyn Fn(Choices, Report) -> Result<(), String> + Send + Sync;
type Last = dyn Fn(Choices) -> Option<Page>;
type Finish = dyn Fn(Choices) -> Result<(), String>;

pub struct Job {
    pub caption: String,
    pub choices: Choices,
    /// The pages before the work, one after the other. Without any, it starts at once.
    pub questions: Box<Questions>,
    /// Asked once more before the work, if this is ticked.
    pub sure: Option<(Choice, String)>,
    /// The user has agreed already that Aegis is closed for this.
    pub closes: bool,
    /// Asked before something is cancelled.
    pub cancel: &'static str,
    /// Title and text while it works.
    pub working: [&'static str; 2],
    pub work: Arc<Work>,
    /// Without a last page, the window closes by itself.
    pub done: Box<Last>,
    /// Runs when the user leaves the last page with its button.
    pub finish: Box<Finish>,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Ask(usize),
    Work,
    Done,
    Failed,
}

pub const BACK: i32 = 3;
/// The number of a box is this and its place in `Choice`.
pub const FIRST_TICK: i32 = 10;
/// Text is no control that somebody can use.
const NOTHING: i32 = -1;

/// While Aegis is open, before and after the user has agreed that it is closed.
pub const OPEN: [&str; 2] = [
    "Aegis is open. Click Close Aegis, or close all its windows yourself. Setup then goes on by itself.",
    "Aegis is closing. If one of its windows asks you something, answer it there. Setup then goes on by itself.",
];
/// Where this text stands.
pub const WORDS: Place = [20, 65, 330, 32];

const NEWS: u32 = WM_APP;
const RESULT: u32 = WM_APP + 1;
const PERCENT: usize = 0;
const STILL_OPEN: usize = 1;
const BEGUN_NOW: usize = 2;
const DOING: usize = 3;

/// Whether the work has begun or was cancelled. Only one of them can happen, and while the user
/// is asked about cancelling, nothing begins.
const FREE: u8 = 0;
const BEGUN: u8 = 1;
const CANCELLED: u8 = 2;
const ASKING: u8 = 3;

const WIDTH: i32 = 370;
const HEIGHT: i32 = 270;
const BANNER: i32 = 44;
/// The line above the buttons.
const LINE: i32 = 234;

/// The colors of the logo (`src/theme.rs`).
const MARK: [COLORREF; 3] = [
    COLORREF(0x0019_0f0b),
    COLORREF(0x00f8_bd38),
    COLORREF(0x00fb_faf9),
];

struct Fonts {
    text: HFONT,
    /// The title in the banner.
    bold: HFONT,
    /// The title of the first and the last page.
    large: HFONT,
}

impl Fonts {
    fn of(&self, look: Look) -> HFONT {
        match look {
            Look::Text => self.text,
            Look::Bold => self.bold,
            Look::Large => self.large,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Text,
    Bold,
    Large,
}

/// One control of the page that is shown.
struct Shown {
    handle: HWND,
    place: Place,
    look: Look,
    white: bool,
}

struct Window {
    handle: HWND,
    back: HWND,
    next: HWND,
    cancel: HWND,
    parts: RefCell<Vec<Shown>>,
    /// Of the page that shows the work.
    words: Cell<HWND>,
    status: Cell<HWND>,
    bar: Cell<HWND>,
    outer: Cell<bool>,
    needs: Cell<Option<Choice>>,
    fonts: RefCell<Option<Fonts>>,
    job: Job,
    step: Cell<Step>,
    choices: Cell<Choices>,
    decided: Arc<AtomicU8>,
    /// Whether the user agreed that Aegis is closed.
    closes: Arc<AtomicBool>,
    failed: Cell<bool>,
}

thread_local! {
    static WINDOW: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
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
        // The first icon of this program.
        let icon = PCWSTR(std::ptr::without_provenance(1));
        // Fails if the class is there already, which is just as good.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(receive),
            hInstance: module(),
            hIcon: LoadIconW(Some(module()), icon).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: class,
            ..Default::default()
        });
        let handle = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class,
            &HSTRING::from(&job.caption),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(module()),
            None,
        )?;
        let button = |label: PCWSTR, kind: i32, id: i32| {
            let style = WS_TABSTOP | WS_VISIBLE | WINDOW_STYLE(kind as u32);
            control(handle, w!("BUTTON"), label, style, WINDOW_EX_STYLE(0), id)
        };
        let window = Rc::new(Window {
            handle,
            back: button(w!("&Back"), BS_PUSHBUTTON, BACK)?,
            next: button(w!("&Next"), BS_DEFPUSHBUTTON, IDOK.0)?,
            cancel: button(w!("Cancel"), BS_PUSHBUTTON, IDCANCEL.0)?,
            parts: RefCell::default(),
            words: Cell::default(),
            status: Cell::default(),
            bar: Cell::default(),
            outer: Cell::new(false),
            needs: Cell::new(None),
            fonts: RefCell::new(None),
            step: Cell::new(Step::Ask(0)),
            choices: Cell::new(job.choices),
            closes: Arc::new(job.closes.into()),
            job,
            decided: Arc::default(),
            failed: Cell::new(false),
        });
        WINDOW.set(Some(window.clone()));
        window.centre();
        window.make_fonts();
        window.ask(0)?;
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

/// A part of the window, without a place yet.
fn control(
    window: HWND,
    class: PCWSTR,
    label: PCWSTR,
    style: WINDOW_STYLE,
    more: WINDOW_EX_STYLE,
    id: i32,
) -> windows::core::Result<HWND> {
    // SAFETY: the window lives, and both strings outlive the call.
    unsafe {
        CreateWindowExW(
            more,
            class,
            label,
            WS_CHILD | style,
            0,
            0,
            0,
            0,
            Some(window),
            Some(HMENU(std::ptr::without_provenance_mut(id as usize))),
            Some(module()),
            None,
        )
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
            WM_COMMAND => match (w.0 & 0xffff) as i32 {
                id if id == IDOK.0 => self.go(),
                id if id == IDCANCEL.0 => self.leave(),
                BACK => self.go_back(),
                _ => self.allow_next(),
            },
            WM_CLOSE => self.leave(),
            NEWS => self.hear(w.0, l.0 as usize),
            RESULT => {
                // SAFETY: `work` made this pointer for this message, which arrives once.
                let result = unsafe { Box::from_raw(l.0 as *mut Result<(), String>) };
                self.end(*result);
            }
            WM_PAINT => self.paint(),
            WM_CTLCOLORSTATIC => {
                let part = HWND(l.0 as *mut _);
                let parts = self.parts.borrow();
                let white = parts.iter().any(|p| p.white && p.handle == part);
                let color = if white { COLOR_WINDOW } else { COLOR_BTNFACE };
                // SAFETY: Windows lends this device context for the message.
                unsafe {
                    let to = HDC(w.0 as *mut _);
                    SetTextColor(to, system(COLOR_WINDOWTEXT));
                    SetBkColor(to, system(color));
                    return Some(LRESULT(GetSysColorBrush(color).0 as isize));
                }
            }
            WM_DPICHANGED => {
                // SAFETY: Windows sends a rectangle with this message.
                unsafe { self.put(self.handle, *(l.0 as *const RECT)) };
                self.make_fonts();
                self.layout();
            }
            // SAFETY: ends the loop of this thread.
            WM_DESTROY => unsafe { PostQuitMessage(0) },
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Shows this question, or starts the work after the last one.
    fn ask(&self, number: usize) -> windows::core::Result<()> {
        let Some(page) = (self.job.questions)(number, self.choices.get()) else {
            return self.work();
        };
        self.open(&page, Step::Ask(number))?;
        self.enable(self.back, number > 0);
        self.enable(self.cancel, true);
        Ok(())
    }

    fn go_back(&self) {
        if let Step::Ask(number @ 1..) = self.step.get() {
            self.remember();
            self.expect(self.ask(number - 1));
        }
    }

    /// Next, Install, Remove or Finish.
    fn go(&self) {
        self.remember();
        let choices = self.choices.get();
        match self.step.get() {
            Step::Ask(number) => {
                if self.needs.get().is_some_and(|needed| !choices.has(needed)) {
                    return;
                }
                let last = (self.job.questions)(number + 1, choices).is_none();
                let sure = self.job.sure.as_ref();
                if let Some((_, text)) = sure.filter(|(c, _)| last && choices.has(*c))
                    && !self.confirm(text, MB_ICONWARNING)
                {
                    return;
                }
                self.expect(self.ask(number + 1));
            }
            Step::Done => match (self.job.finish)(choices) {
                Ok(()) => self.close(),
                Err(e) => self.fail(&e),
            },
            Step::Failed => self.close(),
            // The button works only while Aegis is open.
            Step::Work => {
                self.closes.store(true, Ordering::SeqCst);
                self.wait();
            }
        }
    }

    /// Aegis is open. Offers to close it, until the user has agreed.
    fn wait(&self) {
        let agreed = self.closes.load(Ordering::SeqCst);
        // SAFETY: only asks. The button belongs to this window.
        let offered = unsafe { IsWindowEnabled(self.next) }.as_bool();
        self.write(self.words.get(), OPEN[usize::from(agreed)]);
        self.write(self.status.get(), "Waiting for Aegis to close");
        if agreed && offered {
            self.focus(self.cancel);
            self.enable(self.next, false);
        } else if !agreed && !offered {
            self.write(self.next, "&Close Aegis");
            self.enable(self.next, true);
            self.focus(self.next);
        }
    }

    /// Cancel, Escape and the cross. Work that has begun is finished first.
    fn leave(&self) {
        match self.step.get() {
            Step::Ask(_) => {
                if self.confirm(self.job.cancel, MB_ICONINFORMATION) {
                    self.close();
                }
            }
            Step::Work => {
                if !change(&self.decided, FREE, ASKING) {
                    return;
                }
                if self.confirm(self.job.cancel, MB_ICONINFORMATION) {
                    self.decided.store(CANCELLED, Ordering::SeqCst);
                    self.close();
                } else {
                    self.decided.store(FREE, Ordering::SeqCst);
                }
            }
            Step::Done | Step::Failed => self.close(),
        }
    }

    /// "No" is the answer that changes nothing, so it is the default.
    fn confirm(&self, question: &str, icon: MESSAGEBOX_STYLE) -> bool {
        let (question, caption) = (question.into(), (&self.job.caption).into());
        let kind = MB_YESNO | MB_DEFBUTTON2 | icon;
        // SAFETY: both strings outlive the call.
        let answer = unsafe {
            let (question, caption): (HSTRING, HSTRING) = (question, caption);
            MessageBoxW(Some(self.handle), &question, &caption, kind)
        };
        answer == IDYES
    }

    fn close(&self) {
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { DestroyWindow(self.handle) };
    }

    fn work(&self) -> windows::core::Result<()> {
        let [title, text] = self.job.working;
        let mut page = Page::inner(title, "", "&Next");
        page.parts = vec![
            Part::Text(WORDS, text.into()),
            Part::Text([20, 100, 50, 13], "Status:".into()),
            Part::Text([70, 100, 280, 13], String::new()),
        ];
        self.open(&page, Step::Work)?;
        let bar = self.add(
            w!("msctls_progress32"),
            "",
            (WINDOW_STYLE(0), WINDOW_EX_STYLE(0)),
            NOTHING,
            ([20, 116, 330, 10], Look::Text, false),
        )?;
        let parts = self.parts.borrow();
        let [.., words, _, status, _] = &parts[..] else {
            unreachable!("the parts above")
        };
        self.words.set(words.handle);
        self.status.set(status.handle);
        self.bar.set(bar);
        drop(parts);
        self.layout();
        self.enable(self.cancel, true);
        self.focus(self.cancel);
        self.enable(self.back, false);
        self.enable(self.next, false);

        let (work, decided) = (self.job.work.clone(), self.decided.clone());
        let closes = self.closes.clone();
        let (choices, window) = (self.choices.get(), self.handle.0 as isize);
        std::thread::spawn(move || {
            let window = HWND(window as *mut _);
            let send = |kind: usize, value: usize| {
                // SAFETY: a message without pointers. It fails if the window is gone.
                unsafe { PostMessageW(Some(window), NEWS, WPARAM(kind), LPARAM(value as isize)) }
                    .is_ok()
            };
            let report = |news| match news {
                News::Percent(value) => {
                    send(PERCENT, value as usize) && decided.load(Ordering::SeqCst) != CANCELLED
                }
                News::StillOpen => {
                    send(STILL_OPEN, 0) && decided.load(Ordering::SeqCst) != CANCELLED
                }
                News::MayClose => {
                    closes.load(Ordering::SeqCst) && decided.load(Ordering::SeqCst) == FREE
                }
                News::Doing(task) => send(DOING, task as usize),
                News::Begin => {
                    // While the user is asked, the answer is not known yet.
                    while decided.load(Ordering::SeqCst) == ASKING {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    let begun = change(&decided, FREE, BEGUN);
                    begun && send(BEGUN_NOW, 0)
                }
            };
            let result = Box::into_raw(Box::new(work(choices, &report)));
            // SAFETY: `receive` takes the pointer back. Without a window, it is dropped here.
            unsafe {
                if PostMessageW(Some(window), RESULT, WPARAM(0), LPARAM(result as isize)).is_err() {
                    drop(Box::from_raw(result));
                }
            }
        });
        Ok(())
    }

    fn hear(&self, kind: usize, value: usize) {
        if self.step.get() != Step::Work {
            return;
        }
        match kind {
            PERCENT => {
                // Windows lets the bar glide forward and stay behind the work, but not back.
                for value in [value + 1, value] {
                    // SAFETY: a message with a number only.
                    unsafe { SendMessageW(self.bar.get(), PBM_SETPOS, Some(WPARAM(value)), None) };
                }
            }
            STILL_OPEN => self.wait(),
            DOING => {
                if let Some((_, text)) = Task::ALL.get(value) {
                    self.write(self.status.get(), text);
                }
            }
            _ => {
                self.write(self.words.get(), self.job.working[1]);
                self.write(self.next, "&Next");
                self.enable(self.next, false);
                self.enable(self.cancel, false);
            }
        }
    }

    fn end(&self, result: Result<(), String>) {
        let last = match result {
            Ok(()) => (self.job.done)(self.choices.get()),
            Err(e) => return self.fail(&e),
        };
        match last {
            Some(page) => {
                self.expect(self.open(&page, Step::Done));
                self.enable(self.back, false);
                self.enable(self.cancel, false);
            }
            None => match (self.job.finish)(self.choices.get()) {
                Ok(()) => self.close(),
                Err(e) => self.fail(&e),
            },
        }
    }

    fn fail(&self, error: &str) {
        self.failed.set(true);
        let title = format!("{} did not finish", self.job.caption);
        let page = Page::outer(&title, error.into(), "&Finish");
        if self.open(&page, Step::Failed).is_err() {
            return self.close();
        }
        self.enable(self.back, false);
        self.enable(self.cancel, false);
    }

    /// Without its parts, a page cannot be used.
    fn expect(&self, shown: windows::core::Result<()>) {
        if shown.is_err() {
            self.failed.set(true);
            self.close();
        }
    }

    /// Replaces the page that is shown.
    fn open(&self, page: &Page, step: Step) -> windows::core::Result<()> {
        self.step.set(step);
        self.needs.set(page.needs);
        self.outer.set(page.outer);
        // The buttons stay. One of them keeps the keyboard, and it must be one that works.
        self.enable(self.next, true);
        self.focus(self.next);
        for old in self.parts.take() {
            // SAFETY: the part belongs to this window.
            let _ = unsafe { DestroyWindow(old.handle) };
        }
        for (text, place, look) in page.heading() {
            self.text(text, place, look, true)?;
        }
        let mut first = None;
        for part in &page.parts {
            match part {
                Part::Text(place, text) => {
                    self.text(text, *place, Look::Text, page.outer)?;
                }
                Part::Tick(place, choice, label) => {
                    let id = FIRST_TICK + *choice as i32;
                    let style = WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32);
                    let how = (*place, Look::Text, page.outer);
                    let more = WINDOW_EX_STYLE(0);
                    let tick = self.add(w!("BUTTON"), label, (style, more), id, how)?;
                    let state = WPARAM(usize::from(self.choices.get().has(*choice)));
                    // SAFETY: a message with a number only.
                    unsafe { SendMessageW(tick, BM_SETCHECK, Some(state), None) };
                    first = first.or(page.needs.map(|_| tick));
                }
                Part::Field(place, text) => {
                    let style = WS_TABSTOP | WINDOW_STYLE((ES_READONLY | ES_AUTOHSCROLL) as u32);
                    let how = (*place, Look::Text, false);
                    self.add(w!("EDIT"), text, (style, WS_EX_CLIENTEDGE), NOTHING, how)?;
                }
                Part::Scroll(place, text) => {
                    let kind = WINDOW_STYLE((ES_READONLY | ES_MULTILINE) as u32);
                    let style = WS_TABSTOP | WS_VSCROLL | kind;
                    let how = (*place, Look::Text, true);
                    self.add(w!("EDIT"), text, (style, WS_EX_CLIENTEDGE), NOTHING, how)?;
                }
            }
        }
        // The keyboard goes through the page first, and then through the buttons.
        for button in [self.back, self.next, self.cancel] {
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // SAFETY: the buttons belong to this window.
            let _ = unsafe { SetWindowPos(button, Some(HWND_BOTTOM), 0, 0, 0, 0, how) };
        }
        self.write(self.next, page.next);
        self.layout();
        self.allow_next();
        if let Some(part) = first {
            self.focus(part);
        }
        Ok(())
    }

    fn text(
        &self,
        text: &str,
        place: Place,
        look: Look,
        white: bool,
    ) -> windows::core::Result<HWND> {
        /// An "&" is only an "&".
        const NO_PREFIX: WINDOW_STYLE = WINDOW_STYLE(0x80);
        let how = (NO_PREFIX, WINDOW_EX_STYLE(0));
        self.add(w!("STATIC"), text, how, NOTHING, (place, look, white))
    }

    fn add(
        &self,
        class: PCWSTR,
        label: &str,
        (style, more): (WINDOW_STYLE, WINDOW_EX_STYLE),
        id: i32,
        (place, look, white): (Place, Look, bool),
    ) -> windows::core::Result<HWND> {
        let label = HSTRING::from(label);
        let style = style | WS_VISIBLE;
        let handle = control(self.handle, class, PCWSTR(label.as_ptr()), style, more, id)?;
        self.parts.borrow_mut().push(Shown {
            handle,
            place,
            look,
            white,
        });
        Ok(handle)
    }

    /// Reads the boxes of this page.
    fn remember(&self) {
        let mut choices = self.choices.get();
        for (i, ticked) in choices.0.iter_mut().enumerate() {
            // SAFETY: asks for a part of this window, and then for its state.
            unsafe {
                if let Ok(part) = GetDlgItem(Some(self.handle), FIRST_TICK + i as i32) {
                    let state = SendMessageW(part, BM_GETCHECK, None, None);
                    *ticked = state.0 == BST_CHECKED.0 as isize;
                }
            }
        }
        self.choices.set(choices);
    }

    fn allow_next(&self) {
        if let (Step::Ask(_), Some(needed)) = (self.step.get(), self.needs.get()) {
            self.remember();
            self.enable(self.next, self.choices.get().has(needed));
        }
    }

    fn write(&self, part: HWND, text: &str) {
        // SAFETY: the string outlives the call.
        let _ = unsafe { SetWindowTextW(part, &HSTRING::from(text)) };
    }

    fn enable(&self, part: HWND, enabled: bool) {
        // SAFETY: the part belongs to this window.
        let _ = unsafe { EnableWindow(part, enabled) };
    }

    fn focus(&self, part: HWND) {
        // SAFETY: as above.
        let _ = unsafe { SetFocus(Some(part)) };
    }

    fn dpi(&self) -> i32 {
        // SAFETY: the window lives.
        unsafe { GetDpiForWindow(self.handle) }.max(96) as i32
    }

    fn scaled(&self, units: i32) -> i32 {
        pixels(units, self.dpi())
    }

    fn put(&self, part: HWND, to: RECT) {
        let (width, height) = (to.right - to.left, to.bottom - to.top);
        let how = SWP_NOZORDER | SWP_NOACTIVATE;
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
            let dpi = self.dpi() as u32;
            let _ = AdjustWindowRectExForDpi(&mut size, style, false, WS_EX_CONTROLPARENT, dpi);
            let monitor = MonitorFromWindow(self.handle, MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(monitor, &mut screen);
        }
        let (width, height, room) = (
            size.right - size.left,
            size.bottom - size.top,
            screen.rcWork,
        );
        let left = room.left + (room.right - room.left - width) / 2;
        let top = room.top + (room.bottom - room.top - height) / 2;
        #[rustfmt::skip]
        self.put(self.handle, RECT { left, top, right: left + width, bottom: top + height });
    }

    /// Puts every part in its place.
    fn layout(&self) {
        let fonts = self.fonts.borrow();
        let Some(fonts) = &*fonts else { return };
        let buttons = [(self.back, 180), (self.next, 236), (self.cancel, 304)]
            .map(|(button, left)| (button, [left, 243, 56, 17], fonts.text));
        let parts = self.parts.borrow();
        let parts = parts
            .iter()
            .map(|part| (part.handle, part.place, fonts.of(part.look)));
        for (part, [x, y, width, height], font) in parts.chain(buttons) {
            let [left, top, right, bottom] =
                [x, y, x + width, y + height].map(|units| self.scaled(units));
            #[rustfmt::skip]
            self.put(part, RECT { left, top, right, bottom });
            // SAFETY: the font lives until the next ones are made, which are set at once.
            unsafe {
                SendMessageW(
                    part,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                )
            };
        }
        // SAFETY: the window lives.
        let _ = unsafe { InvalidateRect(Some(self.handle), None, true) };
    }

    fn make_fonts(&self) {
        let old = self.fonts.replace(Some(fonts_for(self.dpi())));
        self.layout();
        drop_fonts(old);
    }

    fn forget_fonts(&self) {
        drop_fonts(self.fonts.take());
    }

    fn paint(&self) {
        let white = if self.outer.get() { LINE } else { BANNER };
        // SAFETY: draws between the two calls that Windows asks for, with objects that live.
        unsafe {
            let mut state = PAINTSTRUCT::default();
            let to = BeginPaint(self.handle, &mut state);
            let right = self.scaled(WIDTH) + 1;
            let area = |top: i32, bottom: i32| RECT {
                left: 0,
                top: self.scaled(top),
                right,
                bottom: self.scaled(bottom),
            };
            FillRect(to, &area(0, white), GetSysColorBrush(COLOR_WINDOW));
            FillRect(
                to,
                &area(white, HEIGHT + 1),
                GetSysColorBrush(COLOR_BTNFACE),
            );
            for line in [BANNER, LINE] {
                if line == LINE || !self.outer.get() {
                    let _ = DrawEdge(to, &mut area(line, line + 2), EDGE_ETCHED, BF_TOP);
                }
            }
            if self.outer.get() {
                self.logo(to, 24, 62, 78);
            } else {
                self.logo(to, 326, 6, 32);
            }
            let _ = EndPaint(self.handle, &state);
        }
    }

    /// The logo as in `src/theme.rs`, without any effects. GDI draws hard edges, so it is drawn
    /// four times as large and made smaller.
    ///
    /// # Safety
    /// `to` must be a device context that can be drawn on.
    unsafe fn logo(&self, to: HDC, left: i32, top: i32, size: i32) {
        const TIMES: i32 = 4;
        let size = self.scaled(size);
        let large = size * TIMES;
        let at = |(x, y): (i32, i32)| POINT {
            x: x * large / 160,
            y: y * large / 160,
        };
        // SAFETY: every object is made here and deleted after it was put back.
        unsafe {
            let draw = CreateCompatibleDC(Some(to));
            let picture = CreateCompatibleBitmap(to, large, large);
            let before = SelectObject(draw, picture.into());
            let all = RECT {
                left: 0,
                top: 0,
                right: large,
                bottom: large,
            };
            FillRect(draw, &all, GetSysColorBrush(COLOR_WINDOW));
            let [base, accent, gem] = MARK;
            let shield: &[(i32, i32)] = &[(80, 10), (140, 35)];
            let round = [
                (140, 100),
                (115, 140),
                (80, 155),
                (45, 140),
                (20, 100),
                (20, 35),
            ];
            let core: &[(i32, i32)] = &[(80, 40), (115, 55), (80, 125), (45, 55)];
            let stone: &[(i32, i32)] = &[(80, 55), (95, 75), (80, 95), (65, 75)];
            for (corners, curve, fill, edge, width) in [
                (shield, &round[..], base, accent, large / 24),
                (core, &[][..], accent, accent, 1),
                (stone, &[][..], gem, gem, 1),
            ] {
                let (brush, pen) = (CreateSolidBrush(fill), CreatePen(PS_SOLID, width, edge));
                let (old_brush, old_pen) = (
                    SelectObject(draw, brush.into()),
                    SelectObject(draw, pen.into()),
                );
                let _ = BeginPath(draw);
                let start = at(corners[0]);
                let _ = MoveToEx(draw, start.x, start.y, None);
                for corner in &corners[1..] {
                    let corner = at(*corner);
                    let _ = LineTo(draw, corner.x, corner.y);
                }
                if !curve.is_empty() {
                    let curve: Vec<_> = curve.iter().map(|p| at(*p)).collect();
                    let _ = PolyBezierTo(draw, &curve);
                }
                let _ = CloseFigure(draw);
                let _ = EndPath(draw);
                let _ = StrokeAndFillPath(draw);
                SelectObject(draw, old_brush);
                SelectObject(draw, old_pen);
                let _ = DeleteObject(brush.into());
                let _ = DeleteObject(pen.into());
            }
            SetStretchBltMode(to, HALFTONE);
            let (left, top) = (self.scaled(left), self.scaled(top));
            let _ = StretchBlt(
                to,
                left,
                top,
                size,
                size,
                Some(draw),
                0,
                0,
                large,
                large,
                SRCCOPY,
            );
            SelectObject(draw, before);
            let _ = DeleteObject(picture.into());
            let _ = DeleteDC(draw);
        }
    }
}

/// The font that Windows uses in its own messages, in the size that the screen asks for.
fn fonts_for(dpi: i32) -> Fonts {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    let size = metrics.cbSize;
    let into = Some((&raw mut metrics).cast());
    // SAFETY: the structure has the size that is named, and outlives the call.
    unsafe {
        let ask = SPI_GETNONCLIENTMETRICS.0;
        let _ = SystemParametersInfoForDpi(ask, size, into, 0, dpi as u32);
        let text = metrics.lfMessageFont;
        let (mut bold, mut large) = (text, text);
        bold.lfWeight = FW_BOLD.0 as i32;
        large.lfHeight = text.lfHeight * 4 / 3;
        Fonts {
            text: CreateFontIndirectW(&text),
            bold: CreateFontIndirectW(&bold),
            large: CreateFontIndirectW(&large),
        }
    }
}

/// Pixels for units of Windows Installer.
fn pixels(units: i32, dpi: i32) -> i32 {
    (units * dpi + 36) / 72
}

fn drop_fonts(fonts: Option<Fonts>) {
    if let Some(old) = fonts {
        for font in [old.text, old.bold, old.large] {
            // SAFETY: the window made them, and no part uses them any more.
            let _ = unsafe { DeleteObject(font.into()) };
        }
    }
}

/// Says whether it was `from` before.
fn change(decided: &AtomicU8, from: u8, to: u8) -> bool {
    let before = decided.compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst);
    before.is_ok()
}

fn system(color: SYS_COLOR_INDEX) -> COLORREF {
    // SAFETY: only reads a number.
    COLORREF(unsafe { GetSysColor(color) })
}
