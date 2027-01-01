//! Opens one real site in Aegis's engine and prints what went wrong. For looking for bugs by
//! hand; the tests never use real sites.
//!   cargo run --release --example site -- <folder> <blocker: on|off|on,dark> <seconds> <address> [script] [earlier script] [after how many seconds, 10]

use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use aegis::cell::Cell;
use aegis::engine::{Config, Engine, Event};
use servo::{EventLoopWaker, LoadStatus, RenderingContext, SoftwareRenderingContext};
use url::Url;

struct Waker(Sender<()>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self(self.0.clone()))
    }
    fn wake(&self) {
        let _ = self.0.send(());
    }
}

const LOOK: &str = "JSON.stringify({text: (document.body?.innerText ?? '').trim().length,
    images: document.images.length,
    broken: [...document.images].filter(i => i.complete && !i.naturalWidth && i.currentSrc).length,
    nodes: document.querySelectorAll('*').length, ready: document.readyState})";

fn main() -> ExitCode {
    if let Some(code) = aegis::sandbox::page_process(servo::run_content_process) {
        return code;
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (dir, blocker) = (Path::new(&arguments[0]), arguments[1].starts_with("on"));
    let seconds: u64 = arguments[2].parse().unwrap();
    let url = Url::parse(&arguments[3]).unwrap();
    let cell = Cell::parse("standard").unwrap();
    let mut profile = cell.open(dir).unwrap();
    profile.settings.developer = true;
    profile.settings.block_ads = blocker;
    if arguments[1].ends_with(",dark") {
        profile.settings.page_theme = aegis::settings::Theme::Dark;
    }
    let (sender, woken) = channel();
    let size = winit::dpi::PhysicalSize::new(1200, 900);
    let context = Rc::new(SoftwareRenderingContext::new(size).unwrap());
    let engine = Engine::new(Config {
        cell,
        profile,
        waker: Box::new(Waker(sender)),
        context: context.clone(),
        dns_roots: aegis::relay::public_roots(),
        tor: Default::default(),
        host_file: None,
        certificates: None,
        counts_as_internet: None,
        cameras: std::sync::Arc::new(aegis::camera::Windows),
    })
    .unwrap();
    let tab = engine.open(url.clone(), 1.0);
    tab.show();
    tab.set_focused(true);
    let started = Instant::now();
    let mut complete = None;
    let script = arguments.get(4).map_or(LOOK, String::as_str);
    let mut asked = false;
    let mut early = arguments.get(5);
    let early_seconds = arguments.get(6).map_or(10., |s| s.parse().unwrap());
    let (answer, answers) = channel();
    // A large page needs a while to count its memory.
    let counts = std::env::var_os("AEGIS_MEMORY").is_some();
    let after = if counts { 15 } else { 3 };
    while started.elapsed() < Duration::from_secs(seconds + after) {
        let _ = woken.recv_timeout(Duration::from_millis(16));
        for event in engine.pump() {
            match event {
                Event::Redraw => tab.paint(),
                Event::Notice(text) => println!("NOTICE {text}"),
                Event::Warning(w) => println!(
                    "WARNING {:?}",
                    w.signs.iter().map(|s| s.rule).collect::<Vec<_>>()
                ),
                Event::OfferDownload(u) => println!("DOWNLOAD {u}"),
                _ => {}
            }
        }
        if complete.is_none()
            && tab.load_status() == LoadStatus::Complete
            && tab.url().is_some_and(|u| u.has_host())
        {
            complete = Some(started.elapsed().as_secs_f32());
        }
        if started.elapsed().as_secs_f32() > early_seconds
            && tab.url().is_some_and(|u| u.has_host())
            && let Some(script) = early.take()
        {
            tab.evaluate_javascript(script, |r| println!("EARLY {r:?}"));
        }
        if !asked && started.elapsed() > Duration::from_secs(seconds) {
            asked = true;
            if counts {
                engine.report_memory(|line| println!("MEMORY {line}"));
            }
            let answer = answer.clone();
            tab.evaluate_javascript(script, move |r| {
                let _ = answer.send(format!("{r:?}"));
            });
        }
    }
    println!(
        "SITE {url}\nTITLE {:?} AT {:?}",
        tab.page_title(),
        tab.url().map(String::from)
    );
    println!(
        "COMPLETE {complete:?}\nLOOK {}",
        answers.try_recv().unwrap_or("no answer".into())
    );
    println!("BLOCKED {:?}", engine.blocked(&tab));
    engine.with_diagnostics(|d| {
        for m in &d.messages {
            println!(
                "{:?} {}",
                m.level,
                m.text
                    .chars()
                    .take(600)
                    .collect::<String>()
                    .replace('\n', " | ")
            );
        }
        for r in d.requests.iter().filter(|r| !r.note.is_empty()) {
            println!(
                "REQUEST {} {}: {}",
                r.kind,
                r.note,
                r.url.chars().take(160).collect::<String>()
            );
        }
        println!("REQUESTS {}", d.requests.len());
    });
    tab.paint();
    let area = servo::DeviceIntRect::from_size(euclid::Size2D::new(1200, 900));
    if let Some(image) = context.read_to_image(area) {
        image.save(dir.join("page.png")).unwrap();
    }
    std::process::exit(0);
}
