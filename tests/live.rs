//! Enforcement tests against the running engine, using only local servers.
//!
//! The engine can start once per process, so each scenario runs in its own
//! process, all at the same time. Wherever a rule blocks something, another
//! scenario shows that the same thing works when the rule is off.

use std::cell::RefCell;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use aegis::camera::{Cameras, Eye, Fault, Picture as CameraPicture};
use aegis::cell::{self, Cell};
use aegis::diagnostics::{Element, Elements, Inspection, MOVED};
use aegis::downloads::{Saved, State};
use aegis::engine::{Config, Engine, Event, Warning};
use aegis::handoff::{self, Outcome, Refusal};
use aegis::ledger::{Change, Level};
use aegis::profile::Profile;
use aegis::settings::{Motion, Settings, Theme};
use aegis::system::now;
use aegis::update::{Source, Turn, Update};
use aegis::window::check_controls;
use aegis::xray::Finding;
use arti_client::config::{TorClientConfigBuilder, dir::FallbackDir};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::{TokioExecutor, TokioIo};
use servo::{
    AuthenticationRequest, ClipboardAction, DeviceIntRect, DeviceIntSize, DevicePoint,
    EmbedderControl, EventLoopWaker, InputEvent, JSValue, JavaScriptEvaluationError, Key, KeyState,
    KeyboardEvent, LoadStatus, MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent,
    RenderingContext, SoftwareRenderingContext, WebView, WheelDelta, WheelEvent, WheelMode,
};
use url::Url;

type Scenario = (&'static str, fn(&Path));

const SCENARIOS: &[Scenario] = &[
    ("pages_run", pages_run),
    ("pages_run_in_the_sandbox", pages_run_in_the_sandbox),
    (
        "pages_cannot_open_local_files",
        pages_cannot_open_local_files,
    ),
    ("new_address_while_loading", new_address_while_loading),
    ("nothing_can_ask_for_permission_in_banking", |dir| {
        no_permission_features("banking", dir)
    }),
    ("nothing_can_ask_for_permission_in_standard", |dir| {
        no_permission_features("standard", dir)
    }),
    ("link_cleaner_on", link_cleaner_on),
    ("link_cleaner_off", link_cleaner_off),
    (
        "link_cleaner_absent_in_banking",
        link_cleaner_absent_in_banking,
    ),
    ("http_allowed_in_standard", http_allowed_in_standard),
    ("http_refused_in_guarded", |dir| {
        http_refused("guarded", dir)
    }),
    ("http_refused_in_banking", |dir| {
        http_refused("banking", dir)
    }),
    ("certificate_override_refused_in_standard", |dir| {
        certificate_override_refused("standard", dir)
    }),
    ("certificate_override_refused_in_guarded", |dir| {
        certificate_override_refused("guarded", dir)
    }),
    ("certificate_override_refused_in_banking", |dir| {
        certificate_override_refused("banking", dir)
    }),
    (
        "downloads_are_offered_and_checked",
        downloads_are_offered_and_checked,
    ),
    ("site_xray", site_xray),
    ("updates_must_be_signed", updates_must_be_signed),
    ("windows_look_for_updates", windows_look_for_updates),
    ("no_answer_about_updates", no_answer_about_updates),
    ("tor_windows_do_not_look_for_updates", |dir| {
        no_look_for_updates("research_tor", dir)
    }),
    ("disposable_windows_do_not_look_for_updates", |dir| {
        no_look_for_updates("standard~", dir)
    }),
    ("session_sweeper", session_sweeper),
    ("other_sites_get_no_cookies", other_sites_get_no_cookies),
    (
        "sites_do_not_reach_the_network",
        sites_do_not_reach_the_network,
    ),
    (
        "no_detour_leads_into_the_network",
        no_detour_leads_into_the_network,
    ),
    (
        "links_from_other_sites_carry_fewer_cookies",
        links_from_other_sites_carry_fewer_cookies,
    ),
    ("ads_are_blocked_in_standard", |dir| {
        ads_are_blocked("standard", dir)
    }),
    ("ads_are_blocked_in_a_cell", |dir| {
        ads_are_blocked("standard+Work", dir)
    }),
    ("pages_have_what_sites_expect", pages_have_what_sites_expect),
    ("icons_take_the_pages_colors", icons_take_the_pages_colors),
    ("drawings_keep_their_shape", drawings_keep_their_shape),
    ("emojis_have_colors", emojis_have_colors),
    (
        "animations_rest_without_a_page",
        animations_rest_without_a_page,
    ),
    ("polygons_cut_boxes", polygons_cut_boxes),
    ("scripts_move_elements", scripts_move_elements),
    (
        "animations_keep_to_their_times",
        animations_keep_to_their_times,
    ),
    ("animations_can_be_played", animations_can_be_played),
    (
        "animations_can_be_found_and_kept",
        animations_can_be_found_and_kept,
    ),
    ("hidden_pages_do_not_animate", hidden_pages_do_not_animate),
    ("pages_hear_of_less_motion", pages_hear_of_less_motion),
    (
        "inline_elements_are_as_large_as_their_blocks",
        inline_elements_are_as_large_as_their_blocks,
    ),
    (
        "pages_get_their_next_width_early",
        pages_get_their_next_width_early,
    ),
    (
        "resting_pages_give_memory_back",
        resting_pages_give_memory_back,
    ),
    ("long_texts_end_with_dots", long_texts_end_with_dots),
    ("animated_pictures_move", animated_pictures_move),
    (
        "small_surfaces_hold_everything",
        small_surfaces_hold_everything,
    ),
    ("shaders_are_kept", shaders_are_kept),
    (
        "pages_change_while_they_scroll",
        pages_change_while_they_scroll,
    ),
    ("fonts_go_while_pages_scroll", fonts_go_while_pages_scroll),
    ("cookies_have_a_largest_size", cookies_have_a_largest_size),
    ("old_pages_are_given_up", old_pages_are_given_up),
    ("files_do_not_fill_the_memory", files_do_not_fill_the_memory),
    (
        "far_pictures_leave_the_memory",
        far_pictures_leave_the_memory,
    ),
    ("masks_cut_out_shapes", masks_cut_out_shapes),
    (
        "boxes_lie_as_in_other_browsers",
        boxes_lie_as_in_other_browsers,
    ),
    ("text_runs_in_columns", text_runs_in_columns),
    ("shared_icons_are_drawn", shared_icons_are_drawn),
    ("icons_come_from_files", icons_come_from_files),
    (
        "styles_can_ask_what_is_inside",
        styles_can_ask_what_is_inside,
    ),
    (
        "styles_of_hidden_boxes_follow_every_change",
        styles_of_hidden_boxes_follow_every_change,
    ),
    (
        "styles_can_ask_how_big_a_box_is",
        styles_can_ask_how_big_a_box_is,
    ),
    (
        "letters_can_have_a_background",
        letters_can_have_a_background,
    ),
    ("text_can_run_down", text_can_run_down),
    ("pages_can_work_later", pages_can_work_later),
    ("stopped_uploads_end", stopped_uploads_end),
    ("pictures_are_fetched_once", pictures_are_fetched_once),
    ("next_page_has_its_own_rules", next_page_has_its_own_rules),
    ("same_ids_are_found", same_ids_are_found),
    ("visible_parts_are_noticed", visible_parts_are_noticed),
    ("layers_lie_in_order", layers_lie_in_order),
    ("the_camera_needs_a_yes", the_camera_needs_a_yes),
    (
        "the_camera_is_only_for_the_page_in_sight",
        the_camera_is_only_for_the_page_in_sight,
    ),
    (
        "no_page_gets_the_camera_by_a_trick",
        no_page_gets_the_camera_by_a_trick,
    ),
    (
        "guarded_asks_for_the_camera_each_time",
        guarded_asks_for_the_camera_each_time,
    ),
    ("hidden_pages_take_less_power", hidden_pages_take_less_power),
    (
        "large_films_get_their_colors_while_they_are_drawn",
        large_films_get_their_colors_while_they_are_drawn,
    ),
    (
        "equal_elements_share_their_values",
        equal_elements_share_their_values,
    ),
    (
        "small_pictures_leave_the_page",
        small_pictures_leave_the_page,
    ),
    ("cached_text_is_packed", cached_text_is_packed),
    ("spare_surfaces_go", spare_surfaces_go),
    ("opacity_changes_alone", opacity_changes_alone),
    (
        "questions_about_one_place_are_quick",
        questions_about_one_place_are_quick,
    ),
    (
        "far_parts_of_a_page_are_left_out",
        far_parts_of_a_page_are_left_out,
    ),
    ("scroll_bars_work", scroll_bars_work),
    (
        "tabs_rest_only_if_nothing_is_lost",
        tabs_rest_only_if_nothing_is_lost,
    ),
    ("two_fingers_enlarge_a_page", two_fingers_enlarge_a_page),
    ("busy_pages_go_on_scrolling", busy_pages_go_on_scrolling),
    ("sound_and_video_play", sound_and_video_play),
    ("films_in_pieces_play", films_in_pieces_play),
    ("places_of_ads_are_hidden", places_of_ads_are_hidden),
    ("ads_are_taken_out_of_films", ads_are_taken_out_of_films),
    (
        "pages_load_before_they_are_reached",
        pages_load_before_they_are_reached,
    ),
    ("zoom_is_kept_for_a_site", |dir| {
        zoom_of_sites("standard", dir)
    }),
    ("no_zoom_is_kept_in_disposable_cells", |dir| {
        zoom_of_sites("standard~", dir)
    }),
    ("web_cryptography_works", web_cryptography_works),
    ("block_lists_are_renewed", block_lists_are_renewed),
    ("sites_do_not_share_the_cache", sites_do_not_share_the_cache),
    (
        "one_connection_carries_a_page",
        one_connection_carries_a_page,
    ),
    (
        "pages_learn_little_about_the_computer",
        pages_learn_little_about_the_computer,
    ),
    (
        "tor_pages_do_not_learn_the_place",
        tor_pages_do_not_learn_the_place,
    ),
    ("lists_open_with_one_click", lists_open_with_one_click),
    (
        "crashed_pages_are_noticed_and_drawn_again",
        crashed_pages_are_noticed_and_drawn_again,
    ),
    ("nothing_crosses_cells", nothing_crosses_cells),
    (
        "disposable_cells_leave_nothing",
        disposable_cells_leave_nothing,
    ),
    ("handoff_between_two_windows", handoff_between_two_windows),
    (
        "handoff_never_reaches_banking",
        handoff_never_reaches_banking,
    ),
    (
        "handoff_refuses_hostile_input",
        handoff_refuses_hostile_input,
    ),
    ("handoff_needs_the_audit_log", handoff_needs_the_audit_log),
    ("audit_log_records_blocks", audit_log_records_blocks),
    (
        "the_first_password_is_always_asked_about",
        the_first_password_is_always_asked_about,
    ),
    (
        "link_guard_lets_the_user_go_on",
        link_guard_lets_the_user_go_on,
    ),
    ("link_guard_stops_in_standard", |dir| {
        link_guard_stops("standard", dir)
    }),
    ("link_guard_stops_in_guarded", |dir| {
        link_guard_stops("guarded", dir)
    }),
    ("link_guard_stops_in_banking", |dir| {
        link_guard_stops("banking", dir)
    }),
    (
        "link_guard_follows_every_way_in",
        link_guard_follows_every_way_in,
    ),
    (
        "link_guard_leaves_ordinary_pages",
        link_guard_leaves_ordinary_pages,
    ),
    ("passwords_are_watched", passwords_are_watched),
    (
        "password_forms_stay_on_their_site",
        password_forms_stay_on_their_site,
    ),
    ("clipboard_commands_are_held", clipboard_commands_are_held),
    (
        "trust_ledger_outlives_the_window",
        trust_ledger_outlives_the_window,
    ),
    ("no_name_leaks_in_standard", |dir| {
        no_name_leaks("standard", dir)
    }),
    ("no_name_leaks_in_guarded", |dir| {
        no_name_leaks("guarded", dir)
    }),
    ("no_name_leaks_in_banking", |dir| {
        no_name_leaks("banking", dir)
    }),
    ("dns_failure_stops_the_page", dns_failure_stops_the_page),
    ("tor_fails_closed", tor_fails_closed),
    ("history_is_kept", history_is_kept),
    ("history_is_not_kept_in_banking", |dir| {
        history_is_not_kept("banking", dir)
    }),
    ("history_is_not_kept_in_disposable_cells", |dir| {
        history_is_not_kept("standard~", dir)
    }),
    ("forget_on_close", forget_on_close),
    ("cookies_outlive_a_crash", cookies_outlive_a_crash),
    ("windows_remember_otherwise", windows_remember_otherwise),
    ("https_only_setting", https_only_setting),
    ("plain_scripts_setting", plain_scripts_setting),
    ("settings_need_the_audit_log", settings_need_the_audit_log),
    ("pages_get_zoom_and_theme", pages_get_zoom_and_theme),
    ("only_pages_that_can_are_dark", only_pages_that_can_are_dark),
    ("loading_can_be_stopped", loading_can_be_stopped),
    ("words_are_found", words_are_found),
    ("sites_can_ask_for_a_sign_in", sites_can_ask_for_a_sign_in),
    ("diagnostics_hide_secrets", diagnostics_hide_secrets),
    ("diagnostics_are_off", diagnostics_are_off),
    (
        "answers_are_shown_to_developers",
        answers_are_shown_to_developers,
    ),
    (
        "elements_and_source_hide_secrets",
        elements_and_source_hide_secrets,
    ),
    ("pages_are_kept_in_memory", |dir| cache_setting(true, dir)),
    ("pages_are_not_kept_in_memory", |dir| {
        cache_setting(false, dir)
    }),
    ("page_text_and_experiments", |dir| {
        engine_choices("standard", dir)
    }),
    ("no_experiments_in_banking", |dir| {
        engine_choices("banking", dir)
    }),
    ("the_reading_list_is_kept", |dir| {
        reading_list("standard", dir)
    }),
    ("no_reading_list_in_disposable_cells", |dir| {
        reading_list("standard~", dir)
    }),
    ("browsing_data_can_be_cleared", browsing_data_can_be_cleared),
    ("downloads_can_be_cancelled", downloads_can_be_cancelled),
    ("pages_have_menus_and_icons", pages_have_menus_and_icons),
    (
        "a_page_that_grows_keeps_its_color",
        a_page_that_grows_keeps_its_color,
    ),
    ("no_dead_controls_in_standard", |dir| {
        no_dead_controls("standard", 1000.0, dir)
    }),
    ("no_dead_controls_in_a_small_window", |dir| {
        no_dead_controls("standard+Work", 480.0, dir)
    }),
    ("no_dead_controls_in_banking", |dir| {
        no_dead_controls("banking", 1000.0, dir)
    }),
    ("no_dead_controls_in_disposable_cells", |dir| {
        no_dead_controls("standard~", 1000.0, dir)
    }),
];

/// Uses the real Tor network, so it runs only when named:
/// `cargo test --release --test live -- real_tor`.
const REAL_TOR: Scenario = ("real_tor", real_tor);

fn main() -> ExitCode {
    if let Some(code) = aegis::sandbox::page_process(run_pages) {
        return code;
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, name, dir] = arguments.as_slice()
        && flag == "--scenario"
    {
        let (_, scenario) = SCENARIOS
            .iter()
            .chain([&REAL_TOR])
            .find(|(n, _)| n == name)
            .expect("known scenario");
        scenario(Path::new(dir));
        // Skips static destructors of a library that expects to live forever.
        std::process::exit(0);
    }
    let filters: Vec<_> = arguments.iter().filter(|a| !a.starts_with('-')).collect();
    let real_tor = filters.iter().any(|f| *f == REAL_TOR.0);
    let real_tor = real_tor.then_some(&REAL_TOR);
    let selected: Vec<_> = SCENARIOS
        .iter()
        .chain(real_tor)
        .filter(|(n, _)| filters.is_empty() || filters.iter().any(|f| n.contains(f.as_str())))
        .collect();
    let next = Mutex::new(selected.iter());
    let failed = Mutex::new(0);
    // A few at a time: each one is a whole browser engine.
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let Some((name, _)) = next.lock().unwrap().next() else {
                        return;
                    };
                    let started = Instant::now();
                    let result = run_apart(name);
                    let seconds = started.elapsed().as_secs_f32();
                    match result {
                        Ok(()) => println!("test {name} ... ok ({seconds:.1}s)"),
                        Err(output) => {
                            println!("test {name} ... FAILED ({seconds:.1}s)\n{output}");
                            *failed.lock().unwrap() += 1;
                        }
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    println!(
        "\nlive result: {} passed; {failed} failed",
        selected.len() - failed
    );
    if failed == 0 && !selected.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_apart(name: &str) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let log = dir.path().join("log.txt");
    let file = fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .args(["--scenario", name])
        .arg(dir.path())
        .env_remove("HOST_FILE")
        .env_remove("REQUEST_METHOD")
        .stdout(Stdio::null())
        .stderr(file)
        .spawn()
        .map_err(|e| e.to_string())?;
    // Only for tests that hang. Using every control takes 42 s here, and up to 90 s on GitHub.
    let deadline = Instant::now() + Duration::from_secs(180);
    let failure = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => break status.to_string(),
            None if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break "timed out".into();
            }
            None => thread::sleep(Duration::from_millis(50)),
        }
    };
    Err(format!(
        "{failure}\n{}",
        fs::read_to_string(log).unwrap_or_default()
    ))
}

// ---- A local web server that records what it is asked for ----

struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
}

fn page(headers: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn read_request(stream: &mut impl Read) -> String {
    let mut request = Vec::new();
    let mut byte = [0];
    while !request.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => request.push(byte[0]),
            _ => break,
        }
        // An encrypted greeting starts with this byte. It is not a request.
        if request == [0x16] {
            return "TLS".into();
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    // Windows cuts a connection that is closed with unread words, so a form is read to its end.
    let length = request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let is_length = name.eq_ignore_ascii_case("content-length");
        is_length.then(|| value.trim().parse().ok())?
    });
    let _ = std::io::copy(&mut stream.take(length.unwrap_or(0)), &mut std::io::sink());
    request
}

impl Server {
    fn start(answer: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Self {
        Self::start_at("127.0.0.1", answer)
    }

    fn start_at(address: &str, answer: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Self {
        Self::listen_at(address, move |mut stream: TcpStream, seen| {
            let request = read_request(&mut stream);
            let path = request.split(' ').nth(1).unwrap_or("").to_owned();
            seen.lock().unwrap().push(request);
            let _ = stream.write_all(&answer(&path));
        })
    }

    /// Answers over TLS with a certificate no one trusts.
    fn start_untrusted_tls() -> Self {
        let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)
        .unwrap();
        let config = Arc::new(config);
        Self::listen(move |stream, seen| {
            let connection = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut tls = rustls::StreamOwned::new(connection, stream);
            let request = read_request(&mut tls);
            if !request.is_empty() {
                seen.lock().unwrap().push(request);
                let _ = tls.write_all(&page("", "<title>reached</title>"));
                tls.conn.send_close_notify();
                let _ = tls.flush();
            }
        })
    }

    fn listen(serve: impl Fn(TcpStream, &Mutex<Vec<String>>) + Send + Sync + 'static) -> Self {
        Self::listen_at("127.0.0.1", serve)
    }

    fn listen_at(
        address: &str,
        serve: impl Fn(TcpStream, &Mutex<Vec<String>>) + Send + Sync + 'static,
    ) -> Self {
        // Browsers refuse some ports that Windows hands out ("bad port" in the Fetch standard).
        const REFUSED: [u16; 19] = [
            1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667,
            6668, 6669, 6679, 6697, 10080,
        ];
        let (listener, port) = loop {
            let listener = TcpListener::bind((address, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            if !REFUSED.contains(&port) {
                break (listener, port);
            }
        };
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (record, serve) = (seen.clone(), Arc::new(serve));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let (record, serve) = (record.clone(), serve.clone());
                thread::spawn(move || serve(stream, &record));
            }
        });
        Self { port, seen }
    }

    fn url(&self, host: &str, path: &str) -> Url {
        Url::parse(&format!("http://{host}:{}{path}", self.port)).unwrap()
    }

    fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    fn asked_for(&self, path: &str) -> Option<String> {
        self.requests()
            .into_iter()
            .find(|r| r.starts_with(&format!("GET {path} ")))
    }
}

// ---- An encrypted DNS server that knows the names ending in .test ----

/// Names that the lists of the ad blocker hold. Here they lead to this computer.
const REAL: [&str; 6] = [
    "static.hotjar.com",
    "bat.bing.com",
    "cleantechnica.com",
    "www.youtube.com",
    "m.youtube.com",
    "notyoutube.com",
];
/// It counts as the internet in the tests. The names ending in `.far.test` lead there.
const INTERNET: &str = "127.0.0.2";

struct Dns {
    url: String,
    roots: rustls::RootCertStore,
    asked: Arc<Mutex<Vec<String>>>,
    broken: Arc<AtomicBool>,
}

impl Dns {
    fn start() -> Self {
        let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
        let mut roots = rustls::RootCertStore::empty();
        roots.add(made.cert.der().clone()).unwrap();
        let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)
        .unwrap();
        tls.alpn_protocols = vec![b"h2".to_vec()];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("https://{}/dns-query", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let broken = Arc::new(AtomicBool::new(false));
        let (record, fail) = (asked.clone(), broken.clone());
        thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let tls = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    let (tls, record, fail) = (tls.clone(), record.clone(), fail.clone());
                    tokio::spawn(async move {
                        let Ok(stream) = tls.accept(stream).await else {
                            return;
                        };
                        let service = hyper::service::service_fn(move |request| {
                            answer_dns(request, record.clone(), fail.clone())
                        });
                        let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                            .serve_connection(TokioIo::new(stream), service)
                            .await;
                    });
                }
            });
        });
        Self {
            url,
            roots,
            asked,
            broken,
        }
    }
}

async fn answer_dns(
    request: http::Request<hyper::body::Incoming>,
    asked: Arc<Mutex<Vec<String>>>,
    broken: Arc<AtomicBool>,
) -> Result<http::Response<Full<Bytes>>, hyper::Error> {
    let mut message = request.into_body().collect().await?.to_bytes().to_vec();
    let mut labels = Vec::new();
    let mut at = 12;
    while message[at] != 0 {
        let end = at + 1 + usize::from(message[at]);
        labels.push(String::from_utf8_lossy(&message[at + 1..end]).into_owned());
        at = end;
    }
    let name = labels.join(".");
    let wants_ipv4 = message[at + 2] == 1;
    message[2] = 0x81;
    if !(name.ends_with(".test") || REAL.contains(&name.as_str())) || name == "leak.test" {
        message[3] = 3; // no such name
    } else if wants_ipv4 {
        message[7] = 1;
        message.extend(b"\xc0\x0c\0\x01\0\x01\0\0\0\x3c\0\x04\x7f\0\0");
        message.push(if name.ends_with(".far.test") { 2 } else { 1 });
    }
    let is_slow = name.ends_with(".slow.test");
    asked.lock().unwrap().push(name);
    if is_slow {
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
    let mut response = http::Response::new(Full::from(message));
    if broken.load(Ordering::Relaxed) {
        *response.status_mut() = http::StatusCode::INTERNAL_SERVER_ERROR;
    }
    Ok(response)
}

// ---- A browser without a window ----

#[derive(Clone)]
struct Waker(Sender<()>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        let _ = self.0.send(());
    }
}

struct Browser {
    dns: Dns,
    context: Rc<SoftwareRenderingContext>,
    engine: Engine,
    tab: WebView,
    woken: Receiver<()>,
    offers: Vec<Url>,
    notices: Vec<String>,
    downloaded: Vec<Result<Saved, String>>,
    findings: Vec<Result<Vec<Finding>, String>>,
    received: Vec<WebView>,
    outcomes: Vec<Outcome>,
    warnings: Vec<Warning>,
    commands: Vec<String>,
    /// Sites that wanted to reach the network, and where.
    near: Vec<(String, String)>,
    opened: Vec<WebView>,
    updates: Vec<Result<Option<Update>, String>>,
    looked: Vec<Result<Option<Update>, String>>,
    installers: Vec<Result<PathBuf, String>>,
    sign_ins: Vec<AuthenticationRequest>,
    found: Vec<(usize, usize)>,
    inspected: Vec<Inspection>,
    elements: Vec<Elements>,
    element: Vec<Option<Box<Element>>>,
    sources: Vec<String>,
    rests: usize,
    camera: Arc<MadeUp>,
    camera_asks: Vec<String>,
    controls: Vec<EmbedderControl>,
    icons: usize,
    pictures: Vec<(u32, u32)>,
    hidden: usize,
}

/// A trap. The DNS server says this name does not exist, and the engine reads
/// this file only when it connects without the relay. So any request for the name
/// that reaches a test server got around encrypted DNS.
const HOSTS: &str = "127.0.0.1 leak.test\n";
/// If this file is there, pages trust the certificates in it and no others.
const TRUSTED: &str = "trusted.pem";

/// A certificate for these names that the pages of the next browser in `dir` trust.
fn trusted_tls(dir: &Path, names: &[&str]) -> rustls::ServerConfig {
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let made = rcgen::generate_simple_self_signed(names).unwrap();
    fs::write(dir.join(TRUSTED), made.cert.pem()).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
    rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![made.cert.der().clone()], key)
    .unwrap()
}

impl Browser {
    fn start(preset: &str, dir: &Path) -> Self {
        Self::start_with(preset, dir, TorClientConfigBuilder::default())
    }

    /// Starts with settings that the user chose the last time.
    fn start_set(id: &str, dir: &Path, change: impl FnOnce(&mut Settings)) -> Self {
        let mut profile = Cell::parse(id).unwrap().open(dir).unwrap();
        change(&mut profile.settings);
        profile.save().unwrap();
        drop(profile);
        Self::start(id, dir)
    }

    fn start_with(id: &str, dir: &Path, tor: TorClientConfigBuilder) -> Self {
        let cell = Cell::parse(id).unwrap();
        let host_file = dir.join("hosts");
        fs::write(&host_file, HOSTS).unwrap();
        let (sender, woken) = channel();
        let size = winit::dpi::PhysicalSize::new(800, 600);
        let context = Rc::new(SoftwareRenderingContext::new(size).unwrap());
        let dns = Dns::start();
        let mut profile = cell.open(dir).unwrap();
        profile.settings.dns_resolver = dns.url.clone();
        let camera = Arc::new(MadeUp::default());
        let engine = Engine::new(Config {
            cell,
            profile,
            dns_roots: dns.roots.clone(),
            tor,
            waker: Box::new(Waker(sender)),
            context: context.clone(),
            host_file: Some(host_file),
            certificates: Some(dir.join(TRUSTED)).filter(|file| file.exists()),
            counts_as_internet: Some(INTERNET.parse().unwrap()),
            cameras: camera.clone(),
        })
        .unwrap();
        let tab = engine.open(Url::parse("about:blank").unwrap(), 1.0);
        tab.show();
        tab.set_focused(true);
        let mut browser = Self {
            dns,
            context,
            engine,
            tab,
            woken,
            offers: Vec::new(),
            notices: Vec::new(),
            downloaded: Vec::new(),
            findings: Vec::new(),
            received: Vec::new(),
            outcomes: Vec::new(),
            warnings: Vec::new(),
            commands: Vec::new(),
            near: Vec::new(),
            opened: Vec::new(),
            updates: Vec::new(),
            looked: Vec::new(),
            installers: Vec::new(),
            sign_ins: Vec::new(),
            found: Vec::new(),
            inspected: Vec::new(),
            elements: Vec::new(),
            element: Vec::new(),
            sources: Vec::new(),
            rests: 0,
            camera,
            camera_asks: Vec::new(),
            controls: Vec::new(),
            icons: 0,
            pictures: Vec::new(),
            hidden: 0,
        };
        browser.wait("the empty tab", |b| {
            b.tab.load_status() == LoadStatus::Complete
        });
        browser
    }

    fn turn(&mut self) {
        let _ = self.woken.recv_timeout(Duration::from_millis(20));
        for event in self.engine.pump() {
            match event {
                Event::Redraw => self.tab.paint(),
                Event::OfferDownload(url) => self.offers.push(url),
                Event::Notice(text) => self.notices.push(text),
                Event::Downloaded(_, result) => self.downloaded.push(result),
                Event::Xray(_, result) => self.findings.push(result),
                Event::Arrived(arrival) => {
                    self.received.extend(self.engine.receive(arrival, 1.0));
                }
                Event::HandedOff(_, outcome) => self.outcomes.push(outcome),
                Event::Warning(warning) => self.warnings.push(warning),
                Event::Command(_, text, _) => self.commands.push(text),
                Event::Near(_, site, host) => self.near.push((site, host)),
                Event::Opened(webview) => self.opened.push(webview),
                Event::UpdateChecked(result) => self.updates.push(result),
                Event::UpdateLooked(result) => self.looked.push(result),
                Event::UpdateReady(result) => self.installers.push(result),
                Event::SignIn(_, request) => self.sign_ins.push(request),
                Event::Found(_, current, count) => self.found.push((current, count)),
                Event::Inspected(_, found) => self.inspected.push(*found),
                Event::Elements(_, found) => self.elements.push(*found),
                Event::Element(_, found) => self.element.push(found),
                Event::Source(_, text) => self.sources.push(text),
                Event::Rests(_) => self.rests += 1,
                Event::Camera(_, site) => self.camera_asks.push(site),
                // The place where an input method would write is nothing to answer.
                Event::Control(_, EmbedderControl::InputMethod(_)) => {}
                Event::Control(_, control) => self.controls.push(control),
                Event::HideControl(_) => self.hidden += 1,
                Event::Icon(_) => self.icons += 1,
                Event::Picture(picture) => self.pictures.push(picture.unwrap().dimensions()),
                _ => {}
            }
        }
    }

    #[track_caller]
    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "waited too long for {what}. Title: {:?}, address: {:?}, notices: {:?}",
                self.tab.page_title(),
                self.tab.url().map(String::from),
                self.notices
            );
            self.turn();
        }
    }

    #[track_caller]
    fn wait_title(&mut self, title: &str) {
        self.wait(&format!("title '{title}'"), |b| {
            b.tab.page_title().as_deref() == Some(title)
        });
    }

    /// Runs the engine for a while, to show that something does not happen.
    fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            self.turn();
        }
    }

    /// The next warning, with its rules.
    #[track_caller]
    fn warning(&mut self) -> (Warning, Vec<&'static str>) {
        self.wait("a warning", |b| !b.warnings.is_empty());
        let warning = self.warnings.remove(0);
        let rules = warning.signs.iter().map(|s| s.rule).collect();
        (warning, rules)
    }

    #[track_caller]
    fn js(&mut self, script: &str) -> JSValue {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let answer = Rc::new(RefCell::new(None));
            let slot = answer.clone();
            self.tab
                .evaluate_javascript(script, move |r| *slot.borrow_mut() = Some(r));
            self.wait("a script", |_| answer.borrow().is_some());
            match answer.take().unwrap() {
                // A new tab has its title a moment before the engine has changed over to its page.
                Err(JavaScriptEvaluationError::WebViewNotReady) if Instant::now() < end => {}
                answer => return answer.unwrap_or_else(|e| panic!("{script}: {e:?}")),
            }
        }
    }

    /// Clicks into the page, as the user would.
    fn click(&mut self, x: f32, y: f32) {
        for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
            let at = DevicePoint::new(x, y);
            let click = MouseButtonEvent::new(action, MouseButton::Primary, at.into());
            self.tab.notify_input_event(InputEvent::MouseButton(click));
        }
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            self.turn();
        }
    }

    /// Reads something from a picture of the page, given its colors at x and y.
    #[track_caller]
    fn see<T: Send + 'static>(
        &mut self,
        read: impl FnOnce(&dyn Fn(u32, u32) -> [u8; 4]) -> T + Send + 'static,
    ) -> T {
        let (sender, picture) = channel();
        self.tab.take_screenshot(None, move |p| {
            let _ = sender.send(p.map(|p| read(&|x, y| p.get_pixel(x, y).0)));
        });
        let mut seen = None;
        self.wait("the picture", |_| {
            seen = picture.try_recv().ok();
            seen.is_some()
        });
        seen.unwrap().unwrap()
    }

    /// What the top left of the page shows.
    fn pixel(&mut self) -> [u8; 4] {
        self.see(|at| at(20, 20))
    }

    fn color(&mut self) -> &'static str {
        color(self.pixel())
    }

    /// What is on the screen at the same place now, also if the page is not ready.
    fn color_now(&self) -> &'static str {
        self.color_at_now(20)
    }

    fn color_at_now(&self, x: u32) -> &'static str {
        let all = DeviceIntRect::from_size(DeviceIntSize::new(800, 600));
        color(self.context.read_to_image(all).unwrap().get_pixel(x, 20).0)
    }

    /// The audit log as `event site detail` lines, after checking its seals.
    fn log(&self) -> Vec<String> {
        self.engine.with_profile(|p| {
            p.audit.verify().unwrap();
            p.audit
                .entries()
                .iter()
                .map(|e| format!("{} {} {}", e.event, e.site, e.detail))
                .collect()
        })
    }

    fn close(self) {
        let Self {
            engine,
            tab,
            received,
            warnings,
            opened,
            sign_ins,
            controls,
            ..
        } = self;
        drop((tab, received, warnings, opened, sign_ins, controls));
        engine.close().unwrap();
    }
}

fn color(pixel: [u8; 4]) -> &'static str {
    match pixel {
        [r, g, b, 255] if r > 200 && g < 60 && b < 60 => "red",
        [r, g, b, 255] if r < 60 && g < 60 && b > 200 => "blue",
        _ => "another color",
    }
}

fn text(value: &str) -> JSValue {
    JSValue::String(value.into())
}

// ---- Scenarios ----

fn pages_run(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>loading</title><p id=p>hi</p><script>document.title = 'sum ' + (40 + 2)</script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("sum 42");
    assert_eq!(b.js("document.getElementById('p').textContent"), text("hi"));
    // Features that are switched off in every preset.
    for name in ["RTCPeerConnection", "Notification", "GPU", "XRSystem"] {
        assert_eq!(
            b.js(&format!("typeof window.{name}")),
            text("undefined"),
            "{name}"
        );
    }
    assert_eq!(b.js("typeof navigator.geolocation"), text("undefined"));
    // A page cannot send the browser to a file on this computer.
    b.js("location.href = 'file:///C:/Windows/win.ini'; 0");
    b.settle();
    assert_eq!(b.tab.url().unwrap().scheme(), "http");
}

/// What this program can do, but a sandboxed copy must not. `aegis::sandbox` starts that
/// copy for every page of every scenario, and it ends itself here if one of these works.
fn reaches_the_computer() -> Vec<&'static str> {
    let own_file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    // Windows' own service answers on this port on every computer.
    let service = "127.0.0.1:135".parse().unwrap();
    [
        ("files", fs::read(own_file).is_ok()),
        (
            "network",
            TcpStream::connect_timeout(&service, Duration::from_millis(300)).is_ok(),
        ),
        (
            "programs",
            Command::new("C:/Windows/System32/whoami.exe")
                .stdout(Stdio::null())
                .status()
                .is_ok(),
        ),
    ]
    .into_iter()
    .filter_map(|(what, reached)| reached.then_some(what))
    .collect()
}

/// What Windows says it does not do for this process, of what `aegis::sandbox` asks for.
fn missing_protections() -> Vec<&'static str> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn GetProcessMitigationPolicy(
            process: *mut std::ffi::c_void,
            policy: i32,
            buffer: *mut std::ffi::c_void,
            length: usize,
        ) -> i32;
    }
    // The number of the policy in winnt.h, and its bits.
    [
        ("places of libraries and memory", 1, 0b0111),
        ("old doors", 6, 0b1),
        ("fonts", 9, 0b1),
        ("foreign libraries", 10, 0b11),
    ]
    .into_iter()
    .filter_map(|(what, policy, bits)| {
        let mut flags = 0u32;
        // SAFETY: each of these answers with four bytes.
        let ok = unsafe {
            GetProcessMitigationPolicy(GetCurrentProcess(), policy, (&raw mut flags).cast(), 4)
        };
        (ok == 0 || flags & bits != bits).then_some(what)
    })
    .collect()
}

fn run_pages(token: String) {
    thread::spawn(|| {
        if !reaches_the_computer().is_empty() || !missing_protections().is_empty() {
            std::process::exit(1);
        }
    });
    servo::run_content_process(token);
}

#[derive(Debug, PartialEq)]
enum Power {
    Full,
    Less,
    /// It is being changed, one part after the other.
    Between,
}

/// How Windows runs this process.
fn power_of(process: u32) -> Power {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::*;
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    // SAFETY: plain questions about a process of this test.
    let (known, class) = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        let size = size_of_val(&state) as u32;
        let known = GetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw mut state).cast(),
            size,
        );
        let class = GetPriorityClass(process);
        CloseHandle(process);
        (known != 0, class)
    };
    assert!(class != 0, "process {process} has ended");
    let is_last = class == IDLE_PRIORITY_CLASS;
    // Windows Server 2022, which GitHub has, does not answer this one.
    let is_slow = match known {
        true => state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0,
        false => is_last,
    };
    match (is_slow, is_last) {
        (false, false) => Power::Full,
        (true, true) => Power::Less,
        _ => Power::Between,
    }
}

/// The processes that run pages for this one, found through their starters.
fn page_processes() -> Vec<u32> {
    let script = format!(
        "$all = Get-CimInstance Win32_Process -Filter \"Name = '{}'\"
         $starters = ($all | Where-Object ParentProcessId -eq {}).ProcessId
         ($all | Where-Object {{ $_.ParentProcessId -in $starters -and $_.CommandLine -like '*--sandboxed-pages*' }}).ProcessId",
        std::env::current_exe().unwrap().file_name().unwrap().display(),
        std::process::id()
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .map(|id| id.parse().unwrap())
        .collect()
}

fn pages_run_in_the_sandbox(dir: &Path) {
    const INNER: &str = "AEGIS_TEST_INNER";
    if std::env::var_os(INNER).is_none() {
        // Closing ends the whole process, with code 1, if Servo waits for the dead page.
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--scenario", "pages_run_in_the_sandbox"])
            .arg(dir)
            .env(INNER, "1")
            .status()
            .unwrap();
        assert!(matches!(status.code(), Some(0 | 1)), "{status}");
        return;
    }
    // Outside the sandbox each of these works, so inside it is the sandbox that stops them.
    assert_eq!(reaches_the_computer(), ["files", "network", "programs"]);
    let missing = missing_protections();
    assert!(missing.contains(&"old doors") && missing.contains(&"foreign libraries"));
    let server = Server::start(|_| page("", "<title>ready</title>"));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    let pages = page_processes();
    assert!(!pages.is_empty(), "no page has a process of its own");
    // Long enough for the attempts in `run_pages`, which would have ended the process.
    b.settle();
    assert_eq!(b.js("1 + 1"), JSValue::Number(2.0));
    // A page that dies takes nothing else with it.
    for id in pages {
        let id = id.to_string();
        let ended = Command::new("taskkill.exe")
            .args(["/F", "/PID", &id])
            .output();
        assert!(ended.unwrap().status.success());
    }
    b.settle();
    let tab = b.engine.open(server.url("127.0.0.1", "/again"), 1.0);
    b.tab = tab;
    b.wait_title("ready");
    b.close();
}

/// The sandbox does not cover what a page asks the browser to do.
fn pages_cannot_open_local_files(dir: &Path) {
    let picture = dir.join("secret.svg");
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>";
    fs::write(&picture, svg).unwrap();
    let file = Url::from_file_path(&picture).unwrap();
    let server = Server::start(move |path| {
        if path == "/open.svg" {
            return page("Content-Type: image/svg+xml\r\n", svg);
        }
        page(
            "",
            &format!(
                "<title>loading</title><script>
                const seen = [];
                for (const address of ['/open.svg', '{file}']) {{
                    const image = new Image();
                    const done = (word) => {{
                        seen.push(address.split(':')[0] + ' ' + word);
                        if (seen.length === 2) document.title = seen.sort().join(', ');
                    }};
                    image.onload = () => done('opened');
                    image.onerror = () => done('refused');
                    image.src = address;
                }}
                </script>"
            ),
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("/open.svg opened, file refused");
    assert!(b.log().contains(&"local-file-refused  ".into()));
}

/// The page is on a loopback address, which counts as secure, so these are
/// missing because Aegis turns them off and not for want of HTTPS.
fn no_permission_features(preset: &str, dir: &Path) {
    let server = Server::start(|_| page("", "<title>ready</title>"));
    let mut b = Browser::start(preset, dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    assert_eq!(b.js("isSecureContext"), JSValue::Boolean(true));
    for name in [
        "permissions",
        "storage",
        "geolocation",
        "bluetooth",
        "clipboard",
    ] {
        assert_eq!(
            b.js(&format!("typeof navigator.{name}")),
            text("undefined"),
            "{name}"
        );
    }
    assert_eq!(b.js("typeof window.Notification"), text("undefined"));
    // Calls would connect past the relay.
    assert_eq!(b.js("typeof window.RTCPeerConnection"), text("undefined"));
    // Only everyday windows can ask for the camera (D-092).
    let camera = match preset {
        "banking" => "undefined",
        _ => "object",
    };
    assert_eq!(b.js("typeof navigator.mediaDevices"), text(camera));
}

/// A camera that sees white on the left and black on the right. Counts how often it was opened,
/// and whether it is on.
#[derive(Default)]
struct MadeUp {
    on: Arc<AtomicUsize>,
    opened: AtomicUsize,
    missing: AtomicBool,
}

/// Counts itself, and knows how wide its pictures should be.
struct MadeUpEye(Arc<AtomicUsize>, u32);

impl Drop for MadeUpEye {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Eye for MadeUpEye {
    fn look(&mut self) -> Result<CameraPicture, Fault> {
        std::thread::sleep(Duration::from_millis(20));
        // Larger ones are red and blue, as films with many lines write it (BT.709).
        if self.1 >= 1280 {
            let lights = [[63_u8; 640], [32; 640]].concat().repeat(720);
            let tints = [[102, 240].repeat(320), [240, 118].repeat(320)].concat();
            return Ok(CameraPicture {
                size: (1280, 720),
                data: [lights, tints.repeat(360)].concat(),
            });
        }
        let row = [[235_u8; 32], [16; 32]].concat();
        let mut data = row.repeat(48);
        data.extend([128; 64 * 24]);
        Ok(CameraPicture {
            size: (64, 48),
            data,
        })
    }
}

impl Cameras for MadeUp {
    fn open(&self, wish: (u32, u32)) -> Result<Box<dyn Eye>, Fault> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        if self.missing.load(Ordering::SeqCst) {
            return Err(Fault::Missing);
        }
        self.on.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(MadeUpEye(self.on.clone(), wish.0)))
    }
}

impl MadeUp {
    fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst) > 0
    }

    fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }
}

const CAMERA_PAGE: &str =
    "<title>ready</title><video id=v muted></video><canvas id=c></canvas><script>
    let said = '', stream, ended = 0;
    const ask = wish => {
        said = '';
        navigator.mediaDevices.getUserMedia(wish ?? { video: true }).then(s => {
            stream = s;
            v.srcObject = s;
            v.play();
            s.getTracks()[0].onended = () => ended++;
            said = 'yes';
        }, e => said = e.name);
        return 0;
    };
    const work = ms => { const end = performance.now() + ms; while (performance.now() < end); };
    const point = (x, y) => {
        c.width = 64; c.height = 48;
        const d = c.getContext('2d');
        d.drawImage(v, 0, 0);
        return d.getImageData(x, y, 1, 1).data[0];
    };
</script>";

impl Browser {
    /// Loads the page that wants the camera, in the tab that the user looks at.
    fn open_camera_page(&mut self, server: &Server) {
        self.js("var old = 1; 0");
        self.engine
            .navigate(&self.tab, server.url("127.0.0.1", "/camera"));
        self.wait("the page", |b| {
            b.js("typeof old + location.pathname + typeof ask") == text("undefined/camerafunction")
        });
        self.camera_asks.clear();
        self.engine.camera_is_seen_by(Some(self.tab.id()));
    }

    /// Asks as the page, and returns what it hears without the user doing anything.
    #[track_caller]
    fn hears(&mut self, wish: &str) -> JSValue {
        self.js(&format!("ask({wish})"));
        self.wait("an answer for the page", |b| b.js("said") != text(""));
        assert!(self.camera_asks.is_empty(), "the user was asked");
        self.js("said")
    }

    /// Asks as the page, and answers as the user.
    #[track_caller]
    fn answers(&mut self, yes: bool) -> JSValue {
        self.js("ask()");
        self.wait("the question", |b| !b.camera_asks.is_empty());
        let site = self.camera_asks.remove(0);
        assert_eq!(site, "127.0.0.1");
        self.engine.answer_camera(&self.tab, &site, yes);
        self.wait("an answer for the page", |b| b.js("said") != text(""));
        self.js("said")
    }
}

/// No page sees anything before the user says yes, and nothing after a no or a stop (D-092).
fn the_camera_needs_a_yes(dir: &Path) {
    let server = Server::start(|path| match path {
        "/early" => page("", &format!("{CAMERA_PAGE}<script>ask()</script>")),
        _ => page("", CAMERA_PAGE),
    });
    let mut b = Browser::start("standard", dir);
    // Many pages ask before they are loaded, some of them from another site than the one before.
    b.engine.camera_is_seen_by(Some(b.tab.id()));
    for site in ["localhost", "127.0.0.1", "127.0.0.1"] {
        b.camera_asks.clear();
        b.engine.navigate(&b.tab, server.url(site, "/early"));
        b.wait("the early question", |b| b.camera_asks == [site]);
        b.wait_title("ready");
        b.settle();
        assert_eq!((b.camera.opened(), b.js("said")), (0, text("")), "{site}");
    }
    b.engine.answer_camera(&b.tab, "127.0.0.1", false);
    b.wait("the refusal", |b| b.js("said") == text("NotAllowedError"));
    b.open_camera_page(&server);
    b.js("ask()");
    b.wait("the question", |b| !b.camera_asks.is_empty());
    b.settle();
    assert_eq!((b.camera.opened(), b.js("said")), (0, text("")));
    assert_eq!(b.camera_asks, ["127.0.0.1"]);
    b.engine.answer_camera(&b.tab, "127.0.0.1", false);
    b.wait("the refusal", |b| b.js("said") == text("NotAllowedError"));
    b.camera_asks.clear();
    // No means no, without another question, until the page is loaded anew.
    assert_eq!(b.hears(""), text("NotAllowedError"));
    assert_eq!(b.camera.opened(), 0);

    b.open_camera_page(&server);
    b.js("ask()");
    b.wait("the question", |b| !b.camera_asks.is_empty());
    // An answer for another site is none for this one.
    b.engine.answer_camera(&b.tab, "other.example", true);
    b.settle();
    assert_eq!((b.camera.opened(), b.js("said")), (0, text("")));
    b.camera_asks.clear();
    b.engine.answer_camera(&b.tab, "127.0.0.1", true);
    b.wait("the picture", |b| {
        b.js("`${said} ${v.videoWidth}x${v.videoHeight} ${v.paused}`") == text("yes 64x48 false")
    });
    assert_eq!(b.engine.camera_is_on(), Some(b.tab.id()));
    // The page can read it, as for a photo or a QR code. The colors are a little off on purpose.
    b.wait("what the camera sees", |b| {
        b.js("String(point(10, 10) > 200 && point(50, 10) < 50)") == text("true")
    });
    assert_eq!(
        b.js("(t => [t.kind, t.label, t.readyState, t.getSettings().width, stream.active].join())(stream.getVideoTracks()[0])"),
        text("video,Camera,live,64,true")
    );

    // The page ends it, and may begin again.
    b.js("stream.getTracks()[0].stop(); 0");
    b.wait("the camera to go off", |b| !b.camera.is_on());
    assert_eq!(
        b.js("[stream.getTracks()[0].readyState, stream.active, ended].join()"),
        text("ended,false,0")
    );
    assert_eq!(b.hears(""), text("yes"));
    assert!(b.camera.is_on());
    // Many do both at once, to change the size.
    for _ in 0..5 {
        assert_eq!(
            b.hears("(stream.getTracks()[0].stop(), undefined)"),
            text("yes")
        );
    }
    b.wait("the camera to go on again", |b| b.camera.is_on());
    // The user ends it, and the page hears of it and cannot begin again.
    b.engine.stop_camera(&b.tab);
    b.wait("the camera to go off", |b| !b.camera.is_on());
    b.wait("the page to hear of it", |b| {
        b.js("String(ended)") == text("1")
    });
    assert_eq!(b.js("stream.getTracks()[0].readyState"), text("ended"));
    let opened = b.camera.opened();
    assert_eq!(b.hears(""), text("NotAllowedError"));
    assert_eq!(b.camera.opened(), opened);
    let told: Vec<String> = b.engine.with_profile(|p| {
        let all = p.audit.entries().iter().map(|e| e.event.clone());
        all.filter(|event| event.starts_with("camera-")).collect()
    });
    let expected = ["refused", "refused", "allowed", "stopped"];
    assert_eq!(told, expected.map(|what| format!("camera-{what}")));
}

/// The camera is on only while the user can see the page together with the sign for it.
fn the_camera_is_only_for_the_page_in_sight(dir: &Path) {
    let server = Server::start(|path| {
        if path == "/slow" {
            thread::sleep(Duration::from_secs(2));
        }
        page("", CAMERA_PAGE)
    });
    let mut b = Browser::start("standard", dir);
    b.open_camera_page(&server);
    assert_eq!(b.answers(true), text("yes"));
    assert!(b.camera.is_on());
    // Another tab, a minimized window, or a page that fills the screen.
    b.engine.camera_is_seen_by(None);
    b.wait("the camera to go off", |b| !b.camera.is_on());
    b.settle();
    assert!(!b.camera.is_on() && b.engine.camera_is_on().is_none());
    assert_eq!(b.js("stream.getTracks()[0].readyState"), text("live"));
    b.engine.camera_is_seen_by(Some(b.tab.id()));
    b.wait("the camera to go on again", |b| b.camera.is_on());
    // A page that hangs does not keep it on.
    b.tab
        .evaluate_javascript("setTimeout(() => work(9000), 0); 0", |_| {});
    let began = Instant::now();
    b.wait("the camera to go off by itself", |b| !b.camera.is_on());
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    b.wait("the page to go on", |b| b.camera.is_on());
    // The yes was for this page, not for the next one, also not for one of the same site.
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/camera?next"));
    b.wait("the camera to go off", |b| !b.camera.is_on());
    b.wait("the next page", |b| {
        b.js("location.search + typeof ask") == text("?nextfunction")
    });
    b.camera_asks.clear();
    assert_eq!(b.answers(false), text("NotAllowedError"));
    // A page asks while the next site is on its way. The yes is for the old one only.
    b.open_camera_page(&server);
    b.engine.navigate(&b.tab, server.url("localhost", "/slow"));
    b.wait("the way to the next site", |b| b.engine.is_loading(&b.tab));
    assert_eq!(b.answers(true), text("yes"));
    b.wait("the next site", |b| {
        b.js("location.pathname + typeof ask") == text("/slowfunction")
    });
    b.wait("the camera to go off", |b| !b.camera.is_on());
    b.camera_asks.clear();
    let opened = b.camera.opened();
    b.js("ask()");
    b.wait("the question", |b| b.camera_asks == ["localhost"]);
    b.engine.answer_camera(&b.tab, "localhost", false);
    b.wait("the refusal", |b| b.js("said") == text("NotAllowedError"));
    assert_eq!(b.camera.opened(), opened);
}

/// Large pictures come to the painter without their colors, which it makes itself. Scripts still get
/// them (D-094).
fn large_films_get_their_colors_while_they_are_drawn(dir: &Path) {
    let server = Server::start(|_| page("", CAMERA_PAGE));
    let mut b = Browser::start_set("standard", dir, |s| {
        s.camera_allowed = vec!["127.0.0.1".into()];
    });
    b.open_camera_page(&server);
    b.js("v.style = 'position: fixed; left: 0; top: 0; width: 400px; height: 225px'; 0");
    let red = |[r, g, b]: [u8; 3]| r > 235 && g < 20 && b < 20;
    let blue = |[r, g, b]: [u8; 3]| r < 20 && g < 20 && b > 235;
    // From one form to the other and back, as when a site changes the quality of a film.
    for wide in [1280, 640, 1280] {
        b.js("stream?.getTracks()[0].stop(); 0");
        b.wait("the camera to go off", |b| !b.camera.is_on());
        let wish = format!(
            "{{ video: {{ width: {wide}, height: {} }} }}",
            wide / 16 * 9
        );
        assert_eq!(b.hears(&wish), text("yes"));
        b.wait("the picture", |b| {
            b.js("String(v.videoWidth)") == text(if wide == 1280 { "1280" } else { "64" })
        });
        b.wait("the colors", |b| {
            // A page that moves all the time is never ready for a picture of it.
            let all = DeviceIntRect::from_size(DeviceIntSize::new(800, 600));
            let now = b.context.read_to_image(all).unwrap();
            let [left, right] = [(100, 100), (300, 100)].map(|(x, y)| {
                let [r, g, b, _] = now.get_pixel(x, y).0;
                [r, g, b]
            });
            match wide {
                1280 => red(left) && blue(right),
                _ => left.iter().all(|c| *c > 235) && right.iter().all(|c| *c < 20),
            }
        });
    }
    let drawn = "(() => { c.width = 1280; c.height = 720; const d = c.getContext('2d');
        d.drawImage(v, 0, 0);
        return [[20, 20], [1200, 700]].map(([x, y]) => {
            const [r, g, b] = d.getImageData(x, y, 1, 1).data;
            return r > 235 && g < 20 && b < 20 ? 'red' : r < 20 && g < 20 && b > 235 ? 'blue' : 'other';
        }).join();
    })()";
    assert_eq!(b.js(drawn), text("red,blue"));
}

/// Billions of processor cycles that a process has used. Windows counts its time only in steps of
/// 15 ms, and work for one picture is often shorter.
fn work_of(process: u32) -> f64 {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryProcessCycleTime(process: HANDLE, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0;
    // SAFETY: a plain question about a process of this test, with room for the answer.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        let known = QueryProcessCycleTime(process, &mut cycles);
        CloseHandle(process);
        assert!(known != 0);
    }
    cycles as f64 / 1e9
}

const LONG_PAGE: &str = "<title>ready</title><style>
    body { margin: 0 } .row { height: 40px; background: rgb(200 200 200) }
    .row span { position: relative; padding: 2px; border: 1px solid red }
    #box { position: fixed; left: 0; top: 0; width: 100px; height: 100px; background: rgb(0 0 255); opacity: 0.5 }
    #box::before { content: ''; position: absolute; left: 50px; top: 50px; width: 50px; height: 50px;
        background: rgb(255 0 0); opacity: 0.5 }
    </style><div id=box></div><div id=rows></div><script>
    const fill = count => rows.innerHTML = Array.from({ length: count }, (_, i) =>
        `<div class=row id=r${i}><span>one</span> <span>two</span> <b>three</b></div>`).join('');
    let frames = 0;
    const each = (count, what) => { frames = 0; const step = () => {
        if (frames++ < count) { what(frames); requestAnimationFrame(step); } else frames = 'done'; }; step(); return 0; };
    </script>";

/// Another opacity needs no new list of what to draw, and everybody sees it (D-093).
fn opacity_changes_alone(dir: &Path) {
    let server = Server::start(|_| page("", LONG_PAGE));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    b.js("rows.innerHTML = ''; document.body.style.background = 'white'; 0");
    let near = |a: u8, b: i32| (i32::from(a) - b).abs() < 4;
    // The box is blue on white, and the one on it red.
    let shows = |b: &mut Browser, outer: f64, inner: f64| {
        let over = |color: f64, below: f64, part: f64| color * part + below * (1.0 - part);
        let alone = [0.0, 0.0, 255.0].map(|color| over(color, 255.0, outer) as i32);
        let both = [(255.0, 0.0), (0.0, 0.0), (0.0, 255.0)];
        let both = both.map(|(color, below)| over(over(color, below, inner), 255.0, outer) as i32);
        b.wait("the opacity", |b| {
            let [at_one, at_both] = b.see(|at| [at(20, 20), at(75, 75)]);
            let same = |at: [u8; 4], to: [i32; 3]| at.iter().zip(to).all(|(a, b)| near(*a, b));
            same(at_one, alone) && same(at_both, both)
        });
    };
    shows(&mut b, 0.5, 0.5);
    for opacity in [0.8, 0.2, 1.0, 0.6, 0.0, 0.4, 0.7] {
        b.js(&format!("box.style.opacity = {opacity}; 0"));
        shows(&mut b, opacity, 0.5);
    }
    // With a change of something else, and after the box came anew.
    b.js("box.style.cssText = 'opacity: 0.3; outline: 1px solid green'; 0");
    shows(&mut b, 0.3, 0.5);
    b.js("box.style.display = 'none'; box.offsetTop; box.style.cssText = 'opacity: 0.9'; 0");
    shows(&mut b, 0.9, 0.5);
    b.js("const s = document.createElement('style'); s.textContent = '#box::before { opacity: 0.25 }';
        document.head.append(s); 0");
    shows(&mut b, 0.9, 0.25);
    // A script that only asks where something is gets in between.
    b.js("box.style.opacity = 0.35; box.getBoundingClientRect(); 0");
    shows(&mut b, 0.35, 0.25);

    b.js("fill(3000); 0");
    b.settle();
    let page = *page_processes().last().unwrap();
    let work = |b: &mut Browser, what: &str| {
        let before = work_of(page);
        b.js(&format!("each(60, n => {what})"));
        b.wait("all changes", |b| b.js("String(frames)") == text("done"));
        work_of(page) - before
    };
    // All rows are in the list only if somebody could see them soon, so they are made small.
    b.js(
        "document.head.append(Object.assign(document.createElement('style'),
        { textContent: '.row { height: 1px; overflow: hidden }' })); 0",
    );
    b.settle();
    let color = work(&mut b, "box.style.background = `rgb(0 ${n} 255)`");
    let opacity = work(&mut b, "box.style.opacity = 0.3 + n / 100");
    assert!(
        opacity < color / 2.0,
        "{opacity} for the opacity, {color} for the color"
    );
}

/// What is far away costs nothing, and is there in time (D-095).
fn far_parts_of_a_page_are_left_out(dir: &Path) {
    let server = Server::start(|path| match path {
        "/inside" => page("", "<body style='margin: 0; background: rgb(0 255 0)'>"),
        _ => page("", LONG_PAGE),
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    let row = |b: &mut Browser, number: usize, color: [u8; 3]| {
        b.wait("the row", |b| {
            let at = b.see(|at| at(700, 300));
            at.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 3)
        });
        let found = b.js("document.elementFromPoint(700, 300).id");
        assert_eq!(found, text(&format!("r{number}")));
    };
    b.js("box.remove(); fill(6000); 0");
    row(&mut b, 7, [200; 3]);
    // Changed while they were far away.
    b.js("r5007.style.background = 'rgb(255 0 0)'; r3007.style.cssText = 'opacity: 0.5; background: rgb(0 0 255)';
        r2007.style.position = 'relative'; r2007.style.background = 'rgb(0 255 255)'; 0");
    b.settle();
    b.js("r3007.style.opacity = 0.25; r1000.style.background = 'rgb(9 9 9)'; 0");
    b.settle();
    for (top, number, color) in [
        (5000, 5007, [255, 0, 0]),
        (3000, 3007, [191, 191, 255]),
        (2000, 2007, [0, 255, 255]),
        (5985, 5992, [200; 3]),
        (993, 1000, [9; 3]),
        (0, 7, [200; 3]),
    ] {
        b.js(&format!("scrollTo(0, {}); 0", top * 40));
        row(&mut b, number, color);
    }
    // Boxes that cut off what is in them lie in the page, and what is in them in the boxes.
    b.js("scrollTo(0, 0); r4507.innerHTML = `<div style='overflow: auto; height: 40px'><div style='height: 90px'>
        </div><div style='height: 90px; background: rgb(255 128 0)'></div></div>`; 0");
    b.settle();
    b.js("r4507.firstChild.scrollTop = 99; 0");
    b.settle();
    b.js("scrollTo(0, 180000); 0");
    b.wait("what is in the box", |b| {
        b.see(|at| at(700, 300)[..3] == [255, 128, 0])
    });
    // A page in the page that was far away, also in such a box.
    b.js("scrollTo(0, 0); r4007.innerHTML = `<div style='overflow: hidden; height: 40px'><iframe src=/inside
        style='border: 0; display: block; width: 800px; height: 40px'></iframe></div>`; 0");
    b.settle();
    b.js("scrollTo(0, 160000); 0");
    b.wait("the page in the page", |b| {
        b.see(|at| at(700, 300)[..3] == [0, 255, 0])
    });
    // Something in front of it that lies far away in the code.
    b.js("scrollTo(0, 0); r5500.innerHTML = `<div id=on style=\"position: fixed; left: 600px; top: 250px;
        width: 200px; height: 100px; background: rgb(255 0 255)\"></div>`; 0");
    b.wait("the box on it", |b| {
        b.see(|at| at(700, 300)[..3] == [255, 0, 255])
    });
    assert_eq!(b.js("document.elementFromPoint(700, 300).id"), text("on"));

    let page = *page_processes().last().unwrap();
    let work = |b: &mut Browser, rows: usize| {
        b.js(&format!("fill({rows}); 0"));
        let change = |b: &mut Browser, times: usize| {
            let what = "r3.style.background = `rgb(0 ${n} 255)`";
            b.js(&format!("each({times}, n => {what})"));
            b.wait("all changes", |b| b.js("String(frames)") == text("done"));
        };
        // The first ones still make the layout of all rows.
        change(b, 10);
        b.settle();
        let before = work_of(page);
        change(b, 200);
        work_of(page) - before
    };
    let (short, long) = (work(&mut b, 400), work(&mut b, 8000));
    assert!(long < short * 5.0, "{short} for 400 rows, {long} for 8,000");
}

const PLACES_PAGE: &str = "<title>wait</title><style>
    body { margin: 7px } .plain { margin: 3px; padding: 2px; border: 1px solid }
    .scrolls { overflow: auto; height: 60px; width: 300px } .tall { height: 300px }
    .turned { transform: translate(13px, 5px) rotate(10deg) scale(1.2); width: 200px }
    .sticky { position: sticky; top: 4px } .fixed { position: fixed; right: 20px; top: 30px }
    .inside { position: absolute; left: 11px; top: 17px } .on { position: relative; left: 5px }
    .columns { columns: 3; height: 50px; width: 400px } .cut { overflow: hidden; height: 40px }
    .deep { perspective: 200px } .deep > * { transform: rotateY(20deg) }
    .grid { display: grid; grid-template-columns: 1fr 2fr } .flex { display: flex; gap: 9px }
    .b::before { content: 'before'; display: block } .none { display: none } .contents { display: contents }
    </style><div id=spacer style='height: 10px'></div><div id=all>
    <div class='plain b'><span>one <b>two</b> three<br>four <i>five <u>six</u></i></span></div>
    <div class='scrolls s'><div class=tall><p>in<div class=on><em>it</em><div class=inside><b>on</b></div></div></div></div>
    <div class='turned plain'><div class=inside>turned</div><div class='scrolls s'><p class=tall>deep <b>er</b></p></div></div>
    <div style='height: 200px'><div class=sticky><b>sticky</b></div></div><div class=fixed><b>fixed</b></div>
    <div class=columns>many words that go on <span>and on and on</span><p>and over to another column</p><p>or to two</p></div>
    <div class=cut><div class=on><div class=turned><div class=sticky><b>all</b></div></div></div></div>
    <div class=deep><div><b>far</b></div></div><div class=grid><p>a<p>b<p class=on>c</div><div class=flex><p>a<p>b</div>
    <table><caption>c</caption><tr><td>1<td><b>2</b><tr><td colspan=2 class=on>3</table>
    <div class=contents><p>contents</p></div><div class=none><b>none</b></div><img width=20 height=10><input><button><b>ok</b></button>
    <float-box><b slot=x>slotted <i>text</i></b></float-box><dialog><b>above all</b></dialog>
    <div style='float: left; width: 90px'>floats <b>here</b></div><ul><li>item <b>x</b></ul></div>
    <div id=rest style='height: 3000px'></div><script>
    customElements.define('float-box', class extends HTMLElement { connectedCallback() {
        this.attachShadow({ mode: 'open' }).innerHTML =
            '<div style=\"position: relative; top: 3px; padding: 4px; overflow: hidden\"><slot name=x></slot></div>'; } });
    document.querySelector('dialog').showModal(); scrollTo(0, 120);
    for (const s of document.querySelectorAll('.s')) s.scrollTop = 33;
    const places = e => JSON.stringify([e.getBoundingClientRect(), [...e.getClientRects()], e.offsetTop, e.offsetLeft,
        e.offsetWidth, e.offsetHeight, e.scrollTop, e.scrollHeight, e.scrollWidth, e.clientTop, scrollY,
        document.documentElement.scrollHeight]);
    const change = () => spacer.style.height = (spacer.offsetHeight + 1) % 50 + 10 + 'px';
    // First with the layout only just changed, then with the layers of the whole page, which
    // `elementFromPoint` makes.
    const compare = () => [...all.querySelectorAll('*')].map(e => {
        change(); const first = places(e);
        document.elementFromPoint(50, 50);
        const then = places(e);
        return first === then ? '' : e.outerHTML.slice(0, 60) + first + ' then ' + then;
    }).filter(wrong => wrong).join('; ');
    document.title = 'ready';
    </script>";

/// Scripts ask where one element is without waiting for the whole page, and hear the same (D-095).
fn questions_about_one_place_are_quick(dir: &Path) {
    let server = Server::start(|path| match path {
        "/long" => page("", LONG_PAGE),
        _ => page("", PLACES_PAGE),
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    b.settle();
    assert_eq!(
        b.js("String(all.querySelectorAll('*').length > 60)"),
        text("true")
    );
    assert_eq!(b.js("compare()"), text(""));
    // What is asked for really is somewhere else after each change.
    let moves = "(() => { const b = all.querySelector('b'); const y = b.getBoundingClientRect().y; change();
        return String(b.getBoundingClientRect().y !== y); })()";
    assert_eq!(b.js(moves), text("true"));
    // If a page or a box gets too short for its place, it is scrolled back.
    let short = "(() => { scrollTo(0, 2000); const box = all.querySelector('.s'); box.scrollTop = 200;
        rest.style.height = 0; const far = scrollY;
        box.firstElementChild.style.cssText = 'height: 70px; overflow: hidden';
        const root = document.documentElement;
        return [far < 2000, box.scrollTop === box.scrollHeight - box.clientHeight, box.scrollTop < 30,
            scrollY <= root.scrollHeight - innerHeight].join(); })()";
    assert_eq!(b.js(short), text("true,true,true,true"));

    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/long"));
    b.wait("the long page", |b| {
        b.js("String(typeof fill)") == text("function")
    });
    b.js("fill(8000); 0");
    b.settle();
    let times = |b: &mut Browser, what: &str| {
        let took = b.js(&format!(
            "(() => {{ const t = performance.now(); for (let i = 0; i < 40; i++) {{
                r3.style.width = 300 + i + 'px'; {what}; }} return String(performance.now() - t); }})()"
        ));
        let JSValue::String(took) = took else {
            panic!("{took:?}")
        };
        took.parse::<f64>().unwrap()
    };
    let whole = times(&mut b, "document.elementFromPoint(700, 300)");
    let one = times(&mut b, "r7.getBoundingClientRect()");
    assert!(
        one < whole * 0.7,
        "{one} ms for one place, {whole} ms for the page"
    );
}

/// Ways around the question.
fn no_page_gets_the_camera_by_a_trick(dir: &Path) {
    let server = Server::start(|path| {
        match path {
        "/inside" => page(
            "",
            "<script>
            const tell = said => parent.postMessage(said, '*');
            if (!navigator.mediaDevices) tell('nothing');
            else navigator.mediaDevices.getUserMedia({ video: true }).then(() => tell('yes'), e => tell(e.name));
            </script>",
        ),
        "/around" => page(
            "",
            "<script>
            var inside = '';
            onmessage = e => inside = e.data;
            document.write(`<iframe allow=camera src='http://localhost:${location.port}/inside'></iframe>`);
            </script>",
        ),
        _ => page("", CAMERA_PAGE),
    }
    });
    let mut b = Browser::start("standard", dir);
    // Not over a connection that others can change.
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("ready");
    assert_eq!(b.js("typeof navigator.mediaDevices"), text("undefined"));

    b.open_camera_page(&server);
    // A page of another site inside this one would ask in its name.
    let inside = server.url("localhost", "/inside");
    b.js(&format!(
        "var inside = ''; onmessage = e => inside = e.data;
        const f = document.createElement('iframe'); f.allow = 'camera'; f.src = '{inside}';
        document.body.append(f); 0"
    ));
    b.wait("the page inside", |b| b.js("inside") != text(""));
    assert_eq!(b.js("inside"), text("NotAllowedError"));
    // Also not while both are still loading.
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/around"));
    b.wait("the page inside", |b| {
        b.js("location.pathname + inside") == text("/aroundNotAllowedError")
    });
    assert!(b.camera_asks.is_empty());
    b.open_camera_page(&server);
    // The way that the engine takes is closed for scripts.
    b.js(
        "var tried = 0; const place = 'https://camera.invalid/look?64,48';
        for (const headers of [{}, { 'Sec-Aegis-Camera': '1' }])
            fetch(place, { mode: 'no-cors', headers }).catch(() => tried++);
        const i = new Image(); i.onerror = () => tried++; i.src = place; 0",
    );
    b.wait("the tries", |b| b.js("String(tried)") == text("3"));
    // Sound is never recorded, and asking for it opens nothing.
    for wish in ["{ audio: true }", "{ audio: true, video: true }"] {
        assert_eq!(b.hears(wish), text("NotFoundError"), "{wish}");
    }
    assert_eq!(b.hears("{}"), text("TypeError"));
    // Whether there is a camera, only a yes tells.
    assert_eq!(
        b.js("navigator.mediaDevices.enumerateDevices().then(all =>
            said = all.map(d => d.kind + d.label + d.deviceId).join()); 'asked'"),
        text("asked")
    );
    b.wait("the list", |b| b.js("said") == text("videoinput"));
    assert!(b.camera_asks.is_empty());
    assert_eq!(b.camera.opened(), 0);

    // The user wants no questions at all.
    b.engine.with_profile(|p| p.settings.camera_asks = false);
    assert_eq!(b.hears(""), text("NotAllowedError"));
    // A site that is always allowed.
    b.engine
        .with_profile(|p| p.settings.camera_allowed = vec!["127.0.0.1".into()]);
    b.open_camera_page(&server);
    assert_eq!(
        b.hears("{ video: { width: { ideal: 1280 } } }"),
        text("yes")
    );
    b.engine.stop_camera(&b.tab);
    b.open_camera_page(&server);
    b.camera.missing.store(true, Ordering::SeqCst);
    assert_eq!(b.hears(""), text("NotFoundError"));
    assert!(!b.camera.is_on());
}

/// Guarded asks each time, also for a site that was allowed for good.
fn guarded_asks_for_the_camera_each_time(dir: &Path) {
    let server = Server::start(|_| page("", CAMERA_PAGE));
    let mut b = Browser::start_set("guarded", dir, |s| {
        s.camera_allowed = vec!["127.0.0.1".into()];
    });
    b.open_camera_page(&server);
    assert_eq!(b.answers(true), text("yes"));
    b.open_camera_page(&server);
    assert_eq!(b.answers(false), text("NotAllowedError"));
}

/// Servo alone ignores an address given while another page is loading.
fn new_address_while_loading(dir: &Path) {
    let server = Server::start(|path| {
        if path == "/slow" {
            thread::sleep(Duration::from_secs(2));
        }
        page("", &format!("<title>{path}</title>"))
    });
    let mut b = Browser::start("standard", dir);
    // The window may put another page in the place of an unused tab, but not of this one.
    assert!(b.engine.is_unused(&b.tab));
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/slow"));
    assert!(!b.engine.is_unused(&b.tab));
    b.wait("the slow request", |_| server.asked_for("/slow").is_some());
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/wanted"));
    b.wait_title("/wanted");
    b.settle();
    assert_eq!(b.tab.page_title().as_deref(), Some("/wanted"));
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|r| r.starts_with("GET /wanted "))
            .count(),
        1
    );
}

/// `/start` links to a page with trackers, which also holds a tracked frame.
fn tracked_site() -> Server {
    Server::start(|path| match path.split('?').next().unwrap() {
        "/start" => page(
            "",
            "<title>start</title><a id=a href='/shop?id=7&utm_source=mail&fbclid=x'>go</a>",
        ),
        "/shop" => page(
            "",
            "<title>shop</title><iframe src='/frame?gclid=1&k=v'></iframe>",
        ),
        _ => page("", "<title>frame</title>"),
    })
}

fn link_cleaner_on(dir: &Path) {
    let server = tracked_site();
    let mut b = Browser::start("standard", dir);
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/start?utm_campaign=z"));
    b.wait_title("start");
    assert_eq!(b.tab.url().unwrap().query(), None);
    b.js("document.getElementById('a').click()");
    b.wait_title("shop");
    b.wait("the frame", |_| server.asked_for("/frame?k=v").is_some());
    assert!(server.asked_for("/shop?id=7").is_some());
    let all = server.requests().join("\n");
    for tracker in ["utm_", "fbclid", "gclid"] {
        assert!(
            !all.contains(tracker),
            "{tracker} reached the server:\n{all}"
        );
    }
}

fn link_cleaner_off(dir: &Path) {
    let server = tracked_site();
    let mut b = Browser::start("standard", dir);
    b.engine.with_profile(|p| p.settings.link_cleaner = false);
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/shop?utm_source=mail"));
    b.wait("the frame", |_| {
        server.asked_for("/frame?gclid=1&k=v").is_some()
    });
    assert!(server.asked_for("/shop?utm_source=mail").is_some());
}

fn link_cleaner_absent_in_banking(dir: &Path) {
    let server = tracked_site();
    let mut b = Browser::start("banking", dir);
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/shop?utm_source=mail"));
    b.wait("the frame", |_| {
        server.asked_for("/frame?gclid=1&k=v").is_some()
    });
}

fn http_allowed_in_standard(dir: &Path) {
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("plain");
}

fn http_refused(preset: &str, dir: &Path) {
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start(preset, dir);
    b.engine
        .navigate(&b.tab, server.url("plain.test", "/secret"));
    b.wait("a connection", |_| !server.requests().is_empty());
    b.settle();
    assert!(
        server.requests().iter().all(|r| r == "TLS"),
        "{:?}",
        server.requests()
    );
    assert_ne!(b.tab.page_title().as_deref(), Some("plain"));
    // Aegis's own downloads follow the same rule.
    b.engine
        .download(server.url("plain.test", "/a.pdf"), dir.join("downloads"));
    b.wait("the download", |b| !b.downloaded.is_empty());
    assert!(
        b.downloaded[0]
            .as_ref()
            .unwrap_err()
            .contains("not encrypted")
    );
    assert!(server.asked_for("/a.pdf").is_none());
}

fn open_untrusted(preset: &str, dir: &Path) -> (Server, Browser) {
    let server = Server::start_untrusted_tls();
    let mut b = Browser::start(preset, dir);
    let url = Url::parse(&format!("https://127.0.0.1:{}/", server.port)).unwrap();
    b.engine.navigate(&b.tab, url);
    b.wait_title("Certificate error");
    assert!(server.requests().is_empty());
    b.js("document.getElementById('allow').click()");
    (server, b)
}

/// Servo 0.9.0 has no working override to compare with, so the notice is what
/// shows that Aegis's own rule acted.
fn certificate_override_refused(preset: &str, dir: &Path) {
    let (server, mut b) = open_untrusted(preset, dir);
    b.wait("the refusal", |b| {
        b.notices.iter().any(|n| n.contains("certificate error"))
    });
    b.settle();
    assert!(server.requests().is_empty(), "{:?}", server.requests());
}

fn downloads_are_offered_and_checked(dir: &Path) {
    let server = Server::start(|path| {
        match path {
        "/" => page("Set-Cookie: sid=1\r\n", "<title>files</title><a id=a href='/invoice.pdf.exe'>get</a>"),
        "/invoice.pdf.exe" => page("", "MZ not really a program"),
        "/moved.pdf" => b"HTTP/1.1 302 Found\r\nLocation: /real.pdf\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        _ => page("", "%PDF-1.7"),
    }
    });
    let downloads: PathBuf = dir.join("downloads");
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("files");
    b.js("document.getElementById('a').click()");
    b.wait("the offer", |b| !b.offers.is_empty());
    b.settle();
    assert!(
        server.asked_for("/invoice.pdf.exe").is_none(),
        "requested before the user agreed"
    );
    assert_eq!(b.tab.page_title().as_deref(), Some("files"));

    let url = b.offers.remove(0);
    b.engine.download(url, downloads.clone());
    b.wait("the download", |b| !b.downloaded.is_empty());
    let saved = b.downloaded.remove(0).unwrap();
    assert!(saved.quarantined && !downloads.join("invoice.pdf.exe").exists());
    assert!(
        server
            .asked_for("/invoice.pdf.exe")
            .unwrap()
            .to_lowercase()
            .contains("cookie: sid=1")
    );

    b.engine
        .download(server.url("127.0.0.1", "/moved.pdf"), downloads.clone());
    b.wait("the second download", |b| !b.downloaded.is_empty());
    let saved = b.downloaded.remove(0).unwrap();
    assert!(!saved.quarantined);
    assert_eq!(saved.path, downloads.join("real.pdf"));
    assert!(
        !server
            .asked_for("/real.pdf")
            .unwrap()
            .to_lowercase()
            .contains("cookie")
    );
}

/// The server is the attacker here: it answers whatever `state` says.
fn updates_must_be_signed(dir: &Path) {
    let key = Ed25519KeyPair::generate().unwrap();
    let hash = |data: &[u8]| -> String {
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, data);
        digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
    };
    let signed = |key: &Ed25519KeyPair, version: &str, installer: &[u8]| {
        let sha256 = hash(installer);
        let signature = key.sign(format!("aegis-update {version} {sha256}").as_bytes());
        let signature = BASE64_STANDARD.encode(signature);
        format!(r#"{{"version":"{version}","sha256":"{sha256}","signature":"{signature}"}}"#)
    };
    // The newest version it claims, the signed statement, and the installer.
    let state = Arc::new(Mutex::new((String::new(), String::new(), "")));
    let answers = state.clone();
    let server = Server::start(move |path| {
        let (version, statement, installer) = answers.lock().unwrap().clone();
        page(
            "",
            &match path {
                "/list" if version.is_empty() => "[]".into(),
                "/list" => format!(r#"[{{"tag_name":"v{version}"}}]"#),
                p if p.ends_with("/update.json") => statement,
                _ => installer.into(),
            },
        )
    });
    // A folder below `dir`, because updates are saved beside the one of the profiles.
    let base = dir.join("browser");
    fs::create_dir(&base).unwrap();
    let mut b = Browser::start("guarded", &base);
    b.engine.updates = Source {
        list: server.url("127.0.0.1", "/list").into(),
        files: server.url("127.0.0.1", "/files").into(),
        key: key.public_key().as_ref().to_vec(),
        ..Source::default()
    };
    b.settle();
    assert!(server.requests().is_empty(), "asked without being told to");

    let good = signed(&key, "99.0.0", b"new");
    let mut check = |version: &str, statement: &str| {
        *state.lock().unwrap() = (version.into(), statement.into(), "new");
        b.engine.check_updates();
        b.wait("the answer", |b| !b.updates.is_empty());
        b.updates.remove(0)
    };
    assert_eq!(check("", ""), Ok(None));
    assert_eq!(check("0.0.1", &signed(&key, "0.0.1", b"new")), Ok(None));
    assert_eq!(check(aegis::update::VERSION, &good), Ok(None));
    let other = Ed25519KeyPair::generate().unwrap();
    assert!(check("99.0.0", &signed(&other, "99.0.0", b"new")).is_err());
    assert!(check("99.0.0", &good.replace(&hash(b"new"), &hash(b"bad"))).is_err());
    assert!(check("99.0.0", "").is_err());
    let old = signed(&key, "0.0.1", b"new");
    assert!(
        check("99.0.0", &old).is_err(),
        "an old release passed as new"
    );
    assert!(check("99.0.0/..", &good).is_err());
    let update = check("99.0.0", &good).unwrap().expect("a newer release");

    let mut get = |installer: &'static str| {
        state.lock().unwrap().2 = installer;
        b.engine.get_update(update.clone());
        b.wait("the installer", |b| !b.installers.is_empty());
        b.installers.remove(0)
    };
    assert!(get("bad").is_err());
    let saved = dir.join("update").join("aegis-setup.exe");
    assert!(!saved.exists(), "an installer nobody signed was saved");
    assert_eq!(get("new"), Ok(saved.clone()));
    assert_eq!(fs::read(&saved).unwrap(), b"new");
    assert!(server.asked_for("/files/v99.0.0/aegis-setup.exe").is_some());
    b.close();
}

/// The project's page with version 99.0.0, and a window that opens.
struct Looking {
    b: Browser,
    server: Server,
    answer: Arc<Mutex<String>>,
    file: PathBuf,
}

impl Looking {
    fn start(id: &str, dir: &Path, list: &str) -> Self {
        let key = Ed25519KeyPair::generate().unwrap();
        let sha256 = "0".repeat(64);
        let signature = key.sign(format!("aegis-update 99.0.0 {sha256}").as_bytes());
        let signature = BASE64_STANDARD.encode(signature);
        let answer = Arc::new(Mutex::new(format!(
            r#"{{"version":"99.0.0","sha256":"{sha256}","signature":"{signature}"}}"#
        )));
        let answers = answer.clone();
        let server = Server::start(move |path| match path {
            "/list" => page("", r#"[{"tag_name":"v99.0.0"}]"#),
            "/none" => page("", "nothing that can be read"),
            _ => page("", &answers.lock().unwrap()),
        });
        // A folder below `dir`, because the file about updates is beside the one of the profiles.
        let base = dir.join("browser");
        fs::create_dir(&base).unwrap();
        let mut b = Browser::start(id, &base);
        b.engine.updates = Source {
            list: server.url("127.0.0.1", list).into(),
            files: server.url("127.0.0.1", "/files").into(),
            key: key.public_key().as_ref().to_vec(),
            calm: Duration::from_millis(200),
        };
        let file = dir.join("updates.json");
        Self {
            b,
            server,
            answer,
            file,
        }
    }

    /// When a window asked, and when there was an answer, in seconds before now.
    fn last(&self, asked: u64, answered: u64) {
        let now = aegis::system::now();
        let (asked, answered) = (now - asked, now - answered);
        let last = format!(r#"{{"asked":{asked},"answered":{answered}}}"#);
        fs::write(&self.file, last).unwrap();
    }

    fn opens(&mut self) -> Turn {
        self.b.engine.look_for_updates().unwrap()
    }

    fn found(&mut self) -> Result<Option<Update>, String> {
        self.b.wait("the answer", |b| !b.looked.is_empty());
        self.b.looked.remove(0)
    }

    fn wants(&self, on: bool) {
        let mut new = self.b.engine.with_profile(|p| p.settings.clone());
        new.check_updates = on;
        self.b.engine.set_settings(new).unwrap();
    }
}

const HOUR: u64 = 3_600;
const DAY: u64 = 24 * HOUR;

/// A window that opens asks by itself, once for all windows, and only if the user wants it
/// (D-085).
fn windows_look_for_updates(dir: &Path) {
    let mut l = Looking::start("standard", dir, "/list");
    // The first time the user can still say no.
    assert_eq!(l.opens(), Turn::First);
    l.wants(false);
    assert_eq!(l.found(), Ok(None));
    l.last(HOUR, HOUR);
    assert_eq!(l.opens(), Turn::Nothing);
    assert!(l.server.requests().is_empty(), "asked against the user");
    l.wants(true);
    fs::remove_file(&l.file).unwrap();

    assert_eq!(l.opens(), Turn::First);
    // Another window that opens at the same time.
    assert_eq!(l.opens(), Turn::Nothing);
    let update = l.found().unwrap().expect("a newer release");
    assert_eq!(update.version, "99.0.0");
    assert_eq!(l.server.requests().len(), 2, "{:?}", l.server.requests());
    // It does not look like an answer to a question of the user.
    assert!(l.b.updates.is_empty());

    l.last(HOUR, HOUR);
    let other = l.answer.lock().unwrap().replace("99.0.0", "98.0.0");
    *l.answer.lock().unwrap() = other;
    assert_eq!(l.opens(), Turn::Ask);
    assert!(l.found().is_err(), "nobody hears of a wrong signature");
    l.b.close();
}

fn no_answer_about_updates(dir: &Path) {
    let mut l = Looking::start("guarded", dir, "/none");
    l.last(HOUR, DAY);
    assert_eq!(l.opens(), Turn::Ask);
    assert_eq!(l.found(), Ok(None));
    l.last(HOUR, 8 * DAY);
    assert_eq!(l.opens(), Turn::Ask);
    assert!(l.found().is_err(), "nobody hears that there is no answer");
    l.b.close();
}

/// Not one request that nobody asked for.
fn no_look_for_updates(id: &str, dir: &Path) {
    let mut l = Looking::start(id, dir, "/list");
    l.wants(true);
    assert_eq!(l.opens(), Turn::Nothing);
    l.last(HOUR, 30 * DAY);
    assert_eq!(l.opens(), Turn::Nothing);
    thread::sleep(Duration::from_secs(1));
    l.b.settle();
    assert!(l.b.looked.is_empty() && l.server.requests().is_empty());
    l.b.close();
}

fn site_xray(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "Set-Cookie: sid=TOPSECRET\r\nX-Content-Type-Options: nosniff\r\nServer: demo/1.2\r\n",
            "<title>x</title>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("x");
    b.engine.xray(server.url("127.0.0.1", "/reviewed"));
    b.wait("the findings", |b| !b.findings.is_empty());
    let found = format!("{:?}", b.findings.remove(0).unwrap());
    assert!(found.contains("Content-Security-Policy") && found.contains("version number"));
    assert!(!found.contains("nosniff") && !found.contains("TOPSECRET"));
    let request = server.asked_for("/reviewed").unwrap().to_lowercase();
    assert!(!request.contains("cookie:"));
}

fn session_sweeper(dir: &Path) {
    let server = Server::start(|path| {
        let cookie = if path == "/set" {
            "Set-Cookie: sid=1; Max-Age=9999\r\n"
        } else {
            ""
        };
        page(
            cookie,
            &format!("<title>{path}</title><script>localStorage.setItem('k', 'v')</script>"),
        )
    });
    let mut b = Browser::start("standard", dir);
    for host in ["old.test", "kept.test", "fresh.test"] {
        b.engine.navigate(&b.tab, server.url(host, "/set"));
        b.wait("the page", |b| {
            b.tab.url().is_some_and(|u| u.host_str() == Some(host))
                && b.tab.page_title().as_deref() == Some("/set")
        });
        assert_eq!(b.js("document.cookie"), text("sid=1"));
    }
    assert!(b.engine.sweep_preview().is_empty(), "nothing is old yet");
    b.engine.with_profile(|p| {
        for host in ["old.test", "kept.test"] {
            assert!(
                p.visits.contains_key(host),
                "{host} was not recorded: {:?}",
                p.visits
            );
            p.visits.insert(host.into(), now() - 15 * 86_400);
        }
        p.settings.sweep_keep = vec!["kept.test".into()];
    });
    let stale = b.engine.sweep_preview();
    assert_eq!(stale, ["old.test"]);
    b.engine.sweep(&stale);
    for (host, expected) in [
        ("old.test", ""),
        ("kept.test", "sid=1"),
        ("fresh.test", "sid=1"),
    ] {
        b.engine.navigate(&b.tab, server.url(host, "/look"));
        b.wait("the page", |b| {
            b.tab.url().is_some_and(|u| u.host_str() == Some(host))
                && b.tab.page_title().as_deref() == Some("/look")
        });
        assert_eq!(b.js("document.cookie"), text(expected), "{host}");
    }
    b.close();
    let jar = fs::read_to_string(dir.join("standard/engine/cookie_jar.json")).unwrap();
    // Its name is there again, because it was visited again. Its cookie is not.
    assert!(jar.contains("\"old.test\": []"), "{jar}");
}

/// Names of the cookies that came with a request, or nothing if it was never made.
fn cookies_sent(server: &Server, host: &str, path: &str) -> Option<String> {
    let request = server.requests().into_iter().find(|r| {
        r.split(' ').nth(1) == Some(path) && r.to_lowercase().contains(&format!("host: {host}:"))
    })?;
    let cookies = request
        .lines()
        .find_map(|l| l.to_lowercase().strip_prefix("cookie: ").map(str::to_owned))
        .unwrap_or_default();
    let mut names: Vec<_> = cookies
        .split("; ")
        .filter_map(|c| Some(c.split_once('=')?.0.to_owned()))
        .collect();
    names.sort();
    Some(names.join(" "))
}

/// Leaves one cookie of each kind when `/login` opens.
fn site_with_cookies(body: impl Fn(&str, &str) -> String + Send + Sync + 'static) -> Server {
    const LOGIN: &str = "Set-Cookie: plain=1\r\nSet-Cookie: lax=1; SameSite=Lax\r\n\
        Set-Cookie: strict=1; SameSite=Strict\r\nSet-Cookie: none=1; SameSite=None\r\n";
    Server::listen(move |mut stream, seen| {
        let request = read_request(&mut stream);
        let path = request.split(' ').nth(1).unwrap_or("").to_owned();
        let port = stream.local_addr().unwrap().port();
        seen.lock().unwrap().push(request);
        let (headers, kind) = match path.split('?').next().unwrap_or("") {
            "/login" => (LOGIN, "html"),
            // Tries to leave a cookie from inside another site.
            "/image" => ("Set-Cookie: late=1; SameSite=None\r\n", "html"),
            "/worker.js" => ("", "javascript"),
            _ => ("", "html"),
        };
        let answer = page(headers, &body(&path, &format!(":{port}")));
        let answer = String::from_utf8(answer).unwrap();
        let _ = stream.write_all(answer.replacen("html", kind, 1).as_bytes());
    })
}

/// What a page inside another site can do, told to the page around it.
const FRAMED: &str = "<script>
    const can = [];
    document.cookie = 'script=1';
    if (document.cookie) can.push('cookie');
    for (const kind of ['localStorage', 'sessionStorage'])
        try { window[kind].k = 1; can.push(kind); } catch (e) {}
    try { new SharedWorker('/shared'); can.push('SharedWorker'); } catch (e) {}
    const bus = new BroadcastChannel('bus');
    bus.onmessage = () => parent.postMessage('heard', '*');
    setInterval(() => bus.postMessage(1), 50);
    new Worker('/worker.js');
    fetch('/inner').then(() => parent.postMessage('can ' + can.join(' '), '*'));
    </script>";

fn other_sites_get_no_cookies(dir: &Path) {
    let server = site_with_cookies(|path, port| {
        match path {
        "/page" | "/page?again" => format!(
            "<title>ready</title><script>
            var got = [];
            onmessage = e => {{ if (!got.includes(e.data)) got.push(e.data); }};
            new Worker('/worker.js');
            </script>
            <img src='http://other.test{port}/image'>
            <iframe src='http://other.test{port}/frame'></iframe>
            <iframe src='http://other.test{port}/frame'></iframe>
            <iframe src='http://www.top.test{port}/own'></iframe>
            <script>fetch('http://other.test{port}/fetch', {{credentials: 'include'}}).catch(() => 0);
            new WebSocket('ws://127.0.0.1{port}/socket');</script>"
        ),
        "/frame" => FRAMED.into(),
        "/own" => "<script>document.cookie = 'own=1'; localStorage.k = 1;
            parent.postMessage('own ' + document.cookie, '*')</script>"
            .into(),
        "/worker.js" => "fetch('/work')".into(),
        path => format!("<title>{path}</title>"),
    }
    });
    let mut b = Browser::start("standard", dir);
    for host in ["other.test", "127.0.0.1", "top.test"] {
        b.engine.navigate(&b.tab, server.url(host, "/login"));
        b.wait("the page", |b| {
            b.tab.url().is_some_and(|u| u.host_str() == Some(host))
                && b.tab.page_title().as_deref() == Some("/login")
        });
    }
    let parts = ["/image", "/frame", "/fetch", "/inner", "/work"];
    let all_asked = |server: &Server| {
        parts
            .iter()
            .all(|path| cookies_sent(server, "other.test", path).is_some())
            && cookies_sent(server, "top.test", "/work").is_some()
            && cookies_sent(server, "127.0.0.1", "/socket").is_some()
    };
    b.engine.navigate(&b.tab, server.url("top.test", "/page"));
    b.wait("every part", |_| all_asked(&server));
    b.wait("the frames", |b| {
        b.js("String(got.length > 1)") == text("true")
    });
    b.settle();
    for path in parts {
        let sent = cookies_sent(&server, "other.test", path);
        assert_eq!(sent.as_deref(), Some(""), "{path}");
    }
    let socket = cookies_sent(&server, "127.0.0.1", "/socket");
    assert_eq!(socket.as_deref(), Some(""));
    // The site itself still has everything, in its workers and frames as well.
    let work = cookies_sent(&server, "top.test", "/work");
    assert_eq!(work.as_deref(), Some("lax none plain strict"));
    assert_eq!(b.js("got.sort().join()"), text("can ,own own=1"));
    let names = |b: &Browser, host| {
        let kept = b.engine.cookies(server.url(host, "/"));
        let mut names: Vec<_> = kept.into_iter().map(|c| c.name).collect();
        names.sort();
        names.join(" ")
    };
    assert_eq!(names(&b, "other.test"), "lax none plain strict");

    // The user allows it on this site. The rule changes at once.
    let allowed = Settings {
        cross_site_cookies: vec!["top.test".into()],
        ..b.engine.with_profile(|p| p.settings.clone())
    };
    b.engine.set_settings(allowed).unwrap();
    assert!(
        b.log()
            .contains(&"setting-changed  Cookies of other sites allowed on top.test".into())
    );
    server.seen.lock().unwrap().clear();
    b.engine
        .navigate(&b.tab, server.url("top.test", "/page?again"));
    b.wait("every part", |_| all_asked(&server));
    b.wait("the frames", |b| b.js("String(got.length)") == text("3"));
    assert_eq!(
        b.js("got.sort().join()"),
        text("can cookie localStorage sessionStorage SharedWorker,heard,own own=1")
    );
    for path in parts {
        let sent = cookies_sent(&server, "other.test", path).unwrap();
        assert!(
            ["none", "late none"].contains(&sent.as_str()),
            "{path}: {sent}"
        );
    }
    assert_eq!(names(&b, "other.test"), "late lax none plain script strict");

    // Not on any other site. The second frame of the page before may still ask for something.
    b.settle();
    server.seen.lock().unwrap().clear();
    b.engine
        .navigate(&b.tab, server.url("third.test", "/page?again"));
    b.wait("every part", |_| {
        parts
            .iter()
            .all(|path| cookies_sent(&server, "other.test", path).is_some())
    });
    for path in parts {
        let sent = cookies_sent(&server, "other.test", path);
        assert_eq!(
            sent.as_deref(),
            Some(""),
            "{path}: {:#?}",
            server.requests()
        );
    }
}

/// Features that YouTube, GitHub and others need before they show anything (D-051).
fn pages_have_what_sites_expect(dir: &Path) {
    // The first script of the page already compares with `document.all`.
    let early = "<!doctype html><script>var early = document.all === null</script>";
    let frame = move |path: &str| {
        page(
            "",
            &format!(
                "{early}<title>{path}</title><script>parent.postMessage(String(early), '*')</script>"
            ),
        )
    };
    let other = Server::start(move |path| frame(path));
    let port = other.port;
    let server = Server::start(move |path| {
        match path {
            "/" => page(
                "",
                &format!(
                    "{early}<title>start</title><style>body {{ margin: 0 }} svg {{ display: block }}</style>
                    <svg xmlns='http://www.w3.org/2000/svg' width=40 height=40 viewBox='0 0 40 40'><g><path fill='#f00' d='M0 0h40v40H0z'/></g></svg>
                    <div id=box style='width: 200px; aspect-ratio: 2'><p id=inner>x</p></div>
                    <script>
                    var seen = false, framed = '';
                    onmessage = e => framed += e.data;
                    </script>
                    <iframe src='/frame'></iframe>
                    <iframe src='http://other.test:{port}/frame'></iframe>
                    <iframe srcdoc=\"{early}<script>parent.postMessage(String(early), '*')</script>\"></iframe>
                    <script>
                    new IntersectionObserver(e => seen = e[0].isIntersecting).observe(box);
                    const sheet = new CSSStyleSheet();
                    sheet.replaceSync('#inner {{ color: rgb(1, 2, 3) }}');
                    document.adoptedStyleSheets = [sheet];
                    </script>"
                ),
            ),
            path => frame(path),
        }
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait("the page", |b| {
        b.js("String(window.seen && framed.length >= 12)") == text("true")
    });
    assert_eq!(b.js("String(early) + framed"), text("truetruetruetrue"));
    // Old scripts take a page with `document.all` for one of Internet Explorer.
    assert_eq!(b.js("document.all ? 'old' : 'new'"), text("new"));
    assert_eq!(b.js("getComputedStyle(inner).color"), text("rgb(1, 2, 3)"));
    assert_eq!(b.js("String(box.offsetHeight)"), text("100"));
    // Near the edge of the window it left old pixels and cut off buttons (D-058).
    assert_eq!(
        b.js("String(CSS.supports('backdrop-filter', 'blur(9px)'))"),
        text("false")
    );

    // Writing an element that contains itself to the console does not end the page.
    b.js("box.self = box; console.log(box); 0");
    assert_eq!(
        b.js("try { document.querySelector('(') } catch (e) { e.name }"),
        text("SyntaxError")
    );

    // The icon is drawn, and its text is XML with one `xmlns`. As HTML it stays what it was.
    let xml = "new XMLSerializer().serializeToString(document.querySelector('svg'))";
    assert_eq!(
        b.js(&format!("String({xml}.split('xmlns=').length)")),
        text("2")
    );
    assert_eq!(
        b.js("String(document.body.innerHTML.split('xmlns=').length)"),
        text("2")
    );
    assert_eq!(b.color(), "red");
    // It is drawn again when a script changes what is inside (patch 20).
    b.js("document.querySelector('path').setAttribute('fill', '#00f'); 0");
    assert_eq!(b.color(), "blue");
    b.js("document.querySelector('path').setAttribute('d', 'M0 0h9v9H0z'); 0");
    assert_eq!(b.color(), "another color");
    b.js("document.querySelector('g').innerHTML = '<path fill=\"#f00\" d=\"M0 0h40v40H0z\"/>'; 0");
    assert_eq!(b.color(), "red");

    b.js("window.open('/new'); 0");
    b.wait("the new tab", |b| !b.opened.is_empty());
    b.tab = b.opened.remove(0);
    b.wait_title("/new");
    assert_eq!(b.js("String(early)"), text("true"));
}

/// Icons inside a page take their colors from the page, as on GitHub and Facebook (patch 24, D-060).
fn icons_take_the_pages_colors(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>start</title><style>
            body { margin: 0; color: #00f; --paint: #f00 }
            svg { display: block; width: 40px; height: 40px }
            #place { height: 40px }
            .css g path { fill: #f00 }
            .top { display: none }
            .server { fill: url(#colors) }
            </style><div id=place></div><div id=other></div><script>
            const shape = 'd=\"M0 0h40v40H0z\"';
            const show = (inside, more = '') => place.innerHTML =
                `<svg viewBox='0 0 40 40' ${more}>${inside}</svg>`;
            const steps = {
                css: () => show(`<g><path ${shape}/></g>`, 'class=css'),
                current: () => show(`<g><path fill=currentColor ${shape}/></g>`),
                variable: () => show(`<g><path style='fill: var(--paint)' ${shape}/></g>`),
                line: () => show(`<path d='M0 20h40' fill=none style='stroke: var(--paint); stroke-width: 40'/>`),
                hidden: () => show(`<path fill=red ${shape}/><g class=top><path fill=blue ${shape}/></g>`),
                server: () => show(`<linearGradient id=colors><stop stop-color=red /></linearGradient>
                    <path class=server ${shape}/>`),
                symbol: () => {
                    other.innerHTML = `<svg style='display: none'><symbol id=icon viewBox='0 0 40 40'>
                        <path fill=currentColor ${shape}/></symbol></svg>`;
                    show(`<use href='#icon'/>`);
                },
                // What the drawing says itself still counts.
                own: () => show(`<style>.a { fill: red }</style><g class=a><path ${shape}/></g>`, 'fill=none'),
                attribute: () => show(`<title>words</title><path fill=red ${shape}/>`, 'fill=blue'),
            };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // The engine says once in 2,000 times that a new drawing is there when it is not yet (VERIFY.md).
    for (step, expected) in [
        ("css", "red"),
        ("current", "blue"),
        ("variable", "red"),
        ("line", "red"),
        ("hidden", "red"),
        ("server", "red"),
        ("symbol", "blue"),
        ("own", "red"),
        ("attribute", "red"),
    ] {
        b.js(&format!("steps.{step}(); 0"));
        b.wait(step, |b| b.color() == expected);
    }
    assert_eq!(b.js("place.innerText"), text(""));

    // It is drawn again when only the color of the page changes, and does not blink then.
    b.js("steps.current(); 0");
    b.wait("the new drawing", |b| b.color() == "blue");
    for (page, expected) in [("#f00", "red"), ("", "blue"), ("#f00", "red")] {
        b.js(&format!(
            "setTimeout(() => document.body.style.color = '{page}', 100); 0"
        ));
        let mut others = 0;
        b.wait(expected, |b| {
            others += usize::from(b.color_now() == "another color");
            b.color_now() == expected
        });
        assert_eq!(others, 0, "{expected}");
        assert_eq!(b.color(), expected);
    }

    // An equal drawing stays when the first one leaves the page.
    b.js("other.innerHTML = place.innerHTML; 0");
    assert_eq!(b.color(), "red");
    b.js("place.remove(); 0");
    assert_eq!(b.color(), "red");

    // Pages inside the page are no different.
    b.js(
        "document.body.innerHTML = `<iframe style='display: block; border: 0' srcdoc='<style>
            body { margin: 0; color: blue }</style><svg width=40 height=40><g><path fill=currentColor
            ${shape}/></g></svg>'></iframe>`; 0",
    );
    b.wait("the icon in the frame", |b| b.color() == "blue");
}

/// A drawing keeps its shape in a box of another one. The sign beside the names of channels on
/// YouTube was an oval (patch 97, D-099).
fn drawings_keep_their_shape(dir: &Path) {
    // The upper half is red and the lower one blue.
    let drawing = |more: &str| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' {more}><path fill='#f00' d='M0 0h24v12H0z'/>\
            <path fill='#00f' d='M0 12h24v12H0z'/></svg>"
        )
    };
    let server = Server::start(move |path| {
        let svg = |more| page("Content-Type: image/svg+xml\r\n", &drawing(more));
        match path {
            "/box.svg" => svg("viewBox='0 0 24 24'"),
            "/sized.svg" => svg("width='24' height='24'"),
            _ => page(
                "",
                &format!(
                    "<title>start</title><style>body {{ margin: 0 }}
                    svg, img, i {{ display: block; width: 40px; height: 80px }}</style>
                    <div id=place></div><script>const drawing = more => `{}`</script>",
                    drawing("${more}")
                ),
            ),
        }
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // At 10, 30, 50 and 70 pixels from the top: red, blue, or nothing.
    for (content, expected) in [
        ("${drawing(`viewBox='0 0 24 24'`)}", ".rb."),
        (
            "${drawing(`viewBox='0 0 24 24' width=24 height=24`)}",
            ".rb.",
        ),
        (
            "${drawing(`viewBox='0 0 24 24' preserveAspectRatio=none`)}",
            "rrbb",
        ),
        (
            "${drawing(`viewBox='0 0 24 24' preserveAspectRatio=xMidYMin`)}",
            "rb..",
        ),
        (
            "${drawing(`viewBox='0 0 24 24' preserveAspectRatio='xMidYMid slice'`)}",
            "rrbb",
        ),
        ("<img src=/box.svg>", ".rb."),
        ("<img src=/sized.svg>", "rrbb"),
        (
            "<i style='background: url(/box.svg) 0 0 / 40px 80px'></i>",
            ".rb.",
        ),
    ] {
        b.js(&format!("place.innerHTML = `{content}`; 0"));
        b.wait(content, |b| {
            let seen = b.see(|at| {
                [10, 30, 50, 70]
                    .map(|y| match at(20, y) {
                        [255, 0, 0, _] => 'r',
                        [0, 0, 255, _] => 'b',
                        [255, 255, 255, _] => '.',
                        _ => '?',
                    })
                    .iter()
                    .collect::<String>()
            });
            seen == expected
        });
    }
}

/// Emojis were black and white (patch 98, D-099).
fn emojis_have_colors(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><meta charset=utf-8><title>start</title><style>
            body { margin: 0; font: 60px/80px Arial; color: #00f }
            .first { font-family: 'Segoe UI Emoji', Arial }
            </style><div id=place></div>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // A heart is red in the font of emojis, and else has the color of the text.
    for (content, expected) in [
        ("<div>\u{2764}\u{fe0f}</div>", "red"),
        ("<div>\u{2764}</div>", "blue"),
        ("<div class=first>\u{2764}</div>", "red"),
        ("<div class=first>\u{2764}\u{fe0e}</div>", "blue"),
        (
            "<div style='font-weight: bold'>\u{2764}\u{fe0f}</div>",
            "red",
        ),
        (
            "<div style='transform: scaleX(-1); width: 80px'>\u{2764}\u{fe0f}</div>",
            "red",
        ),
        // Three more that are always emojis, without one pixel of the text's color.
        ("<div>\u{1f600}\u{1f447}\u{1f525}</div>", "no blue"),
    ] {
        b.js(&format!("place.innerHTML = `{content}`; 0"));
        b.wait(content, |b| {
            b.see(move |at| {
                let (mut red, mut blue, mut others) = (0, 0, 0);
                for (x, y) in (0..240).flat_map(|x| (0..80).map(move |y| (x, y))) {
                    match at(x, y) {
                        [r, g, b, _] if r > 180 && g < 130 && b < 150 => red += 1,
                        [r, g, b, _] if r < 60 && g < 60 && b > 200 => blue += 1,
                        [255, 255, 255, _] => {}
                        _ => others += 1,
                    }
                }
                match expected {
                    "red" => red > 500 && blue == 0,
                    "blue" => blue > 500 && red == 0,
                    _ => red + others > 3000 && blue == 0,
                }
            })
        });
    }
}

/// An animation in one color after the other, each for 200 ms.
fn animation(side: u16, colors: &[[u8; 3]]) -> Vec<u8> {
    let mut file = b"GIF89a".to_vec();
    file.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
    // Four colors, then that it repeats for ever.
    file.extend([0x91, 0, 0]);
    file.extend((0..4).flat_map(|i| colors.get(i).copied().unwrap_or_default()));
    file.extend(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0");
    for color in 0..colors.len() as u32 {
        file.extend([0x21, 0xf9, 4, 0, 20, 0, 0, 0, 0x2c, 0, 0, 0, 0]);
        file.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
        file.extend([0, 2]);
        // Codes of three bits: 4 forgets the ones before, so that they stay so short. 5 ends.
        let mut codes = Vec::new();
        for _ in 0..usize::from(side).pow(2).div_ceil(2) {
            codes.extend([4, color, color]);
        }
        codes.push(5);
        let (mut bits, mut count, mut bytes) = (0u32, 0, Vec::new());
        for code in codes {
            bits |= code << count;
            count += 3;
            while count >= 8 {
                bytes.push(bits as u8);
                bits >>= 8;
                count -= 8;
            }
        }
        bytes.push(bits as u8);
        for part in bytes.chunks(255) {
            file.push(part.len() as u8);
            file.extend(part);
        }
        file.push(0);
    }
    file.push(0x3b);
    file
}

/// The painter's surfaces have 1024 x 1024 pixels (patch 67, D-075). What does not fit into one
/// is drawn all the same: many pictures, many large letters, and wide parts with effects.
fn small_surfaces_hold_everything(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>loading</title><style>
            body { margin: 0; background: white; overflow: hidden }
            img, i, div { position: absolute }
            i { font: 80px/80px Consolas; color: black; white-space: pre }
            .e { filter: invert(1); left: 0; height: 250px }
            .e div { inset: 0; background: rgb(255, 0, 0) }
            </style><script>
            // 420 pictures of 64 x 64 pixels. Of each, the first 20 columns can be seen.
            const side = document.createElement('canvas');
            side.width = side.height = 64;
            const brush = side.getContext('2d');
            const waiting = [];
            for (let n = 0; n < 420; n++) {
                brush.fillStyle = `rgb(${n % 21 * 12}, ${Math.floor(n / 21) * 12}, 77)`;
                brush.fillRect(0, 0, 64, 64);
                const picture = new Image();
                picture.src = side.toDataURL();
                picture.style = `left: ${n % 42 * 19}px; top: ${Math.floor(n / 42) * 20}px`;
                waiting.push(picture.decode());
                document.documentElement.append(picture);
            }
            // Letters of 30 sizes. The last of each size is a full block that can be seen.
            for (let n = 0; n < 30; n++) {
                const line = document.createElement('i');
                line.textContent = '\\u2588 ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz';
                line.style = `font-size: ${60 + n}px; top: 270px; left: ${n * 26}px;
                    width: ${60 + n}px; overflow: hidden; height: 60px`;
                document.documentElement.append(line);
            }
            // Six parts with an effect, each 780 x 250 pixels, and of each a stripe can be seen.
            for (let n = 0; n < 6; n++) {
                const part = document.createElement('div');
                part.className = 'e';
                part.style = `top: ${350 + n * 40}px; width: 780px`;
                part.innerHTML = `<div></div><div style='background: rgb(0, ${n * 40}, 9)'></div>`;
                document.documentElement.append(part);
            }
            Promise.all(waiting).then(() => document.title = 'ready', e => document.title = e);
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("ready");
    b.settle();
    let wrong = b.see(|at| {
        let near = |x, y, color: [u32; 3]| {
            let is = at(x, y);
            let same = is
                .iter()
                .zip(color)
                .all(|(a, b)| b.abs_diff((*a).into()) < 6);
            (!same).then(|| format!("{x} {y}: {is:?}, not {color:?}"))
        };
        let pictures = (0..420).filter_map(|n| {
            let color = [n % 21 * 12, n / 21 * 12, 77];
            near(n % 42 * 19 + 9, n / 42 * 20 + 10, color)
        });
        let letters = (0..30).filter_map(|n| near(n * 26 + 8, 300, [0; 3]));
        let effects = (0..6).filter_map(|n| near(400, 370 + n * 40, [255, 255 - n * 40, 246]));
        pictures.chain(letters).chain(effects).collect::<Vec<_>>()
    });
    assert!(wrong.is_empty(), "{}: {wrong:?}", wrong.len());
}

/// Their pictures are read from the memory of the page (patch 60, D-072).
fn animated_pictures_move(dir: &Path) {
    // One that is copied, because it is small, and one that is not.
    let files = [40, 400].map(|side| animation(side, &[[255, 0, 0], [0, 0, 255], [0, 255, 0]]));
    let server = Server::listen(move |mut stream: TcpStream, _| {
        let request = read_request(&mut stream);
        let file = ["GET /small", "GET /large"]
            .iter()
            .position(|p| request.starts_with(p));
        let answer = match file {
            Some(n) => {
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/gif\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    files[n].len()
                );
                [head.as_bytes(), &files[n]].concat()
            }
            None => page(
                "",
                "<title>loading</title><style>body { margin: 0 } img { position: absolute; top: 0 }</style>
                <img src=/small.gif><img src=/large.gif style='left: 100px'>
                <script>onload = () => document.title = 'loaded'</script>",
            ),
        };
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("loaded");
    // Each comes, in this order, and again after the last one.
    for x in [20, 300] {
        let mut seen = Vec::new();
        b.wait("all colors", |b| {
            let [r, g, bl, _] = b.see(move |at| at(x, 20));
            let color = match (r, g, bl) {
                (255, 0, 0) => 0,
                (0, 0, 255) => 1,
                (0, 255, 0) => 2,
                other => panic!("{other:?} at {x}"),
            };
            if seen.last() != Some(&color) {
                seen.push(color);
            }
            seen.len() > 5
        });
        assert!(
            seen.windows(2).all(|two| (two[0] + 1) % 3 == two[1]),
            "{seen:?}"
        );
    }
    // Others that take their place are not mixed up with them.
    b.js("for (const i of document.images) i.src = i.src.includes('small') ? '/large.gif?2' : '/small.gif?2'; 0");
    b.wait("the other way round", |b| {
        b.js("[...document.images].map(i => i.complete && i.naturalWidth).join()") == text("400,40")
    });
    b.settle();
    let at = b.see(|at| [at(90, 300), at(130, 20)]);
    assert!(
        at.iter()
            .all(|c| c[..3].contains(&255) && c[..3].contains(&0)),
        "{at:?}"
    );
}

/// The programs of the graphics card, which take long to make (patch 61, D-072).
fn shaders_are_kept(dir: &Path) {
    // The engine starts only once in a process.
    const CELL: &str = "AEGIS_TEST_CELL";
    if let Ok(id) = std::env::var(CELL) {
        let server = Server::start(|_| {
            page(
                "",
                "<title>start</title><style>body { margin: 0; background: #f00 }</style>
                <p style='margin: 200px; border-radius: 9px; box-shadow: 0 0 9px; filter: blur(2px)'>text",
            )
        });
        let mut b = Browser::start(&id, dir);
        b.engine.navigate(&b.tab, server.url("plain.test", "/"));
        b.wait_title("start");
        assert_eq!(b.color(), "red");
        b.settle();
        return b.close();
    }
    let look = |id: &str| {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--scenario", "shaders_are_kept"])
            .arg(dir)
            .env(CELL, id)
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
    };
    let file = dir.join("standard").join("engine").join("shaders");
    // Tabs that keep nothing do not keep these either.
    look("standard~");
    assert!(
        find(dir, "shaders").is_empty(),
        "{:?}",
        find(dir, "shaders")
    );
    look("standard");
    let first = fs::read(&file).unwrap();
    assert!(first.len() > 10_000);
    // The second start needs nothing new, so the file is not written again.
    let written = fs::metadata(&file).unwrap().modified().unwrap();
    look("standard");
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), written);
    // The card must not get a damaged file. It is made again.
    let mut damaged = first.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 1;
    for bad in [damaged, first[..first.len() / 2].to_vec(), Vec::new()] {
        fs::write(&file, &bad).unwrap();
        look("standard");
        assert!(fs::read(&file).unwrap().len() > 10_000);
        assert_ne!(fs::read(&file).unwrap(), bad);
    }
}

fn file(kind: &str, content: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        content.len()
    );
    [head.as_bytes(), content].concat()
}

/// Turns the wheel by a little, up and down, until `done`.
fn scroll_until(b: &mut Browser, what: &str, done: &str) {
    let began = Instant::now();
    let mut turns = 0;
    loop {
        for _ in 0..20 {
            let delta = WheelDelta {
                x: 0.0,
                y: if turns % 40 < 20 { -30.0 } else { 30.0 },
                z: 0.0,
                mode: WheelMode::DeltaPixel,
            };
            let at = DevicePoint::new(700.0, 300.0);
            let event = WheelEvent::new(delta, at.into(), Default::default());
            b.tab.notify_input_event(InputEvent::Wheel(event));
            turns += 1;
            b.turn();
        }
        assert!(!b.engine.has_crashed(&b.tab), "the page stopped working");
        if b.js(done) == text("true") {
            return;
        }
        assert!(
            began.elapsed() < Duration::from_secs(40),
            "waited for {what}: {:?}",
            b.js("`${rounds} ${window.at}`")
        );
    }
}

/// The page is scrolled after a script has changed it and before it is drawn again. Then the list
/// of its pictures is older than its boxes (patch 57, D-072). Tumblr stopped because of it.
fn pages_change_while_they_scroll(dir: &Path) {
    let server = Server::start(|request| {
        if request.starts_with("/picture") {
            return file("image/gif", &animation(40, &[[0, 0, 255]]));
        }
        page(
            "",
            "<title>start</title><style>
            body { margin: 0; height: 9000px }
            #boxes div { width: 60px; height: 20px; overflow: scroll }
            </style><div id=boxes></div><script>
            var rounds = 0;
            const work = ms => { const end = performance.now() + ms; while (performance.now() < end); };
            const box = '<div><p style=\"height: 90px\"></p><img src=/picture></div>';
            const change = () => {
                boxes.innerHTML = rounds++ % 2 ? '' : box.repeat(60);
                // The boxes are asked for, but nothing is drawn yet.
                document.elementFromPoint(5, 5);
                work(6);
                setTimeout(change, 1);
            };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    b.js("change(); 0");
    scroll_until(&mut b, "400 changes", "String(rounds > 400)");
    assert!(!b.engine.has_crashed(&b.tab));
}

/// Fonts that a page does not use any more are deleted. Until the page is drawn again, its text is
/// still there (patch 63, D-072). The whole browser stopped because of it.
fn fonts_go_while_pages_scroll(dir: &Path) {
    // All its letters are equally wide, unlike those of the font that is there without it.
    let font = egui::FontDefinitions::default().font_data["Hack"]
        .font
        .to_vec();
    const WIDTH: &str = "const next = () => new Promise(requestAnimationFrame);
        const width = () => document.querySelector('span').getBoundingClientRect().width;";
    let server = Server::start(move |request| {
        if request.starts_with("/font") {
            return file("font/ttf", &font);
        }
        if request.starts_with("/frame") {
            return page(
                "",
                &format!(
                    "<style>@font-face {{ font-family: Own; src: url(/font?frame) }}
                    p {{ font: 20px Own, serif }}</style>
                    <p><span>iiiiiiiiiiiiiii</span></p><script>{WIDTH}
                    const wait = async () => {{
                        while (width() < 100) await next();
                        parent.postMessage('ready', '*');
                    }};
                    wait()</script>"
                ),
            );
        }
        page(
            "",
            &format!(
                "<title>start</title><style>
                body {{ margin: 0; height: 9000px; font: 20px Own, serif }}
                </style><div id=place></div><script>{WIDTH}
                var rounds = 0, at;
                place.innerHTML = '<p><span>iiiiiiiiiiiiiii</span> iiiiiiiiiii iiiiiiiiiiii</p>'.repeat(30);
                const change = async () => {{
                    const style = document.createElement('style');
                    style.textContent = '@font-face {{ font-family: Own; src: url(/font?' + rounds + ') }}';
                    const other = width();
                    at = 'a font comes';
                    document.head.append(style);
                    while (width() == other) await next();
                    await next();
                    at = 'a font goes';
                    style.remove();
                    while (width() != other) await next();
                    at = 'a frame comes and goes';
                    const frame = document.createElement('iframe');
                    const ready = new Promise(done => onmessage = done);
                    frame.src = '/frame?' + rounds;
                    place.prepend(frame);
                    await ready;
                    await next();
                    await next();
                    frame.remove();
                    rounds++;
                    change();
                }};
                </script>"
            ),
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    b.js("change(); 0");
    scroll_until(&mut b, "25 changes", "String(rounds > 25)");
    assert!(!b.engine.has_crashed(&b.tab));
}

/// All files with this name.
fn find(folder: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(find(&path, name));
        } else if entry.file_name() == name {
            found.push(path);
        }
    }
    found
}

/// Servers refuse requests with more. YouTube counts on it (patch 59, D-072).
fn cookies_have_a_largest_size(dir: &Path) {
    let server = Server::start(|path| {
        let headers = match path {
            "/" => format!(
                "Set-Cookie: fits={}\r\nSet-Cookie: more={}\r\n",
                "a".repeat(4092),
                "a".repeat(4093)
            ),
            _ => String::new(),
        };
        page(&headers, "<title>start</title>")
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let sizes = "document.cookie.split('; ').map(c => c.slice(0, 5) + c.length).sort().join()";
    assert_eq!(b.js(sizes), text("fits=4097"));
    b.js("document.cookie = 'page=' + 'b'.repeat(4092); document.cookie = 'huge=' + 'b'.repeat(4093); 0");
    assert_eq!(b.js(sizes), text("fits=4097,page=4097"));
    // One that is too large does not replace the one that is there.
    b.js("document.cookie = 'page=' + 'c'.repeat(700000); document.cookie = 'x=1'; 0");
    assert_eq!(b.js(sizes), text("fits=4097,page=4097,x=13"));
    b.js("fetch('/next').then(() => document.title = 'asked'); 0");
    b.wait_title("asked");
    let seen = server.seen.lock().unwrap();
    let request = seen.iter().find(|r| r.starts_with("GET /next")).unwrap();
    assert!(request.contains("page=bbb") && request.len() < 9500);
}

/// What processes take, in MB, as the Task Manager shows it.
fn memory_of(processes: &[u32]) -> i64 {
    let ids: Vec<_> = processes.iter().map(u32::to_string).collect();
    let script = format!(
        "[int]((Get-Process -Id {} | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)",
        ids.join(",")
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    let answer = String::from_utf8_lossy(&output.stdout);
    answer.trim().parse().unwrap()
}

/// What a page threw away goes back to Windows when the page rests, and sooner when nobody sees it
/// (patch 99, D-099).
fn resting_pages_give_memory_back(dir: &Path) {
    let server = Server::start(|_| page("", "<title>start</title><p>page"));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("start");
    let page = *page_processes().last().unwrap();
    let full = |b: &mut Browser| {
        b.js("var all = Array.from({length: 1500000}, (_, n) => ({n: [n]})); 0");
        let full = memory_of(&[page]);
        assert!(full > 100, "{full} MB");
        full
    };
    // Nothing tells the engine that these are no longer needed.
    let forget = "all = null; 0";
    let before = full(&mut b);
    b.js(forget);
    let goes_back = |b: &mut Browser, before: i64| {
        let (begin, mut now) = (Instant::now(), before);
        while now > before - 60 && begin.elapsed() < Duration::from_secs(25) {
            let pause = Instant::now();
            while pause.elapsed() < Duration::from_secs(1) {
                b.turn();
            }
            now = memory_of(&[page]);
        }
        assert!(now <= before - 60, "{before} MB before, {now} MB after");
    };
    goes_back(&mut b, before);
    // What the page still uses stays.
    b.js("var kept = Array.from({length: 1000}, (_, n) => 'a' + n); 0");
    b.click(5.0, 5.0);
    let before = full(&mut b);
    b.tab.hide();
    b.js(forget);
    goes_back(&mut b, before);
    assert_eq!(b.js("kept[999] + kept.length"), text("a9991000"));
}

/// Bytes without any order, which no program can pack. Always the same for the same number.
fn noise(number: u64, length: usize) -> Vec<u8> {
    let mut state = number.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || {
        state = state
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        (state >> 56) as u8
    };
    (0..length).map(|_| next()).collect()
}

fn answer_to_keep(kind: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: max-age=3600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

/// Files that a page loaded are kept for the next time, but not all of them (patch 58, D-072).
fn files_do_not_fill_the_memory(dir: &Path) {
    // Each has 2 MB.
    let server = Server::listen(|mut stream: TcpStream, seen| {
        let request = read_request(&mut stream);
        let path = request.split(' ').nth(1).unwrap_or_default();
        let answer = match path[1..].parse() {
            Ok(number) => answer_to_keep("application/octet-stream", &noise(number, 2 << 20)),
            Err(_) => page("", "<title>start</title>"),
        };
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let before = memory_of(&[std::process::id()]);
    let load = |b: &mut Browser, from: u32, to: u32| {
        b.js(&format!(
            "(async () => {{
                for (let n = {from}; n < {to}; n++) {{
                    const file = await (await fetch('/' + n)).arrayBuffer();
                    if (file.byteLength !== 2 << 20) throw n;
                }}
                document.title = 'loaded {to}';
            }})(); 0"
        ));
        b.wait_title(&format!("loaded {to}"));
    };
    load(&mut b, 0, 150);
    let after = memory_of(&[std::process::id()]);
    assert!(
        after - before < 170,
        "{before} MB, after 300 MB of files {after} MB"
    );
    // The newest ones do not come from the server again.
    let asked = server.seen.lock().unwrap().len();
    load(&mut b, 140, 150);
    assert_eq!(server.seen.lock().unwrap().len(), asked);
}

/// Text in the cache is packed, and nobody who gets it notices (D-097).
fn cached_text_is_packed(dir: &Path) {
    // Each has 3 MB and no line twice, as the scripts of large sites.
    fn script(number: u32) -> String {
        let line = |n: u32| {
            let other = n.wrapping_mul(2_654_435_761) ^ number;
            format!("function f{n}(a, b) {{ return a * {other} + b.length; }}\n")
        };
        let text: String = (0..56_000).map(line).collect();
        format!("{text}window.last = {number};\n")
    }
    let server = Server::listen(|mut stream: TcpStream, seen| {
        let request = read_request(&mut stream);
        let path = request.split(' ').nth(1).unwrap_or_default();
        let answer = match path[1..].parse() {
            Ok(number) => answer_to_keep("text/javascript", script(number).as_bytes()),
            Err(_) => page("", "<title>start</title>"),
        };
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let sum = |text: &str| {
        text.bytes().fold(7_u32, |sum, byte| {
            sum.wrapping_mul(31).wrapping_add(byte.into())
        })
    };
    let load = |b: &mut Browser, title: &str| {
        b.js(&format!(
            "window.sums = []; (async () => {{
                for (let n = 0; n < 20; n++) {{
                    const file = new Uint8Array(await (await fetch('/' + n)).arrayBuffer());
                    let sum = 7;
                    for (const byte of file) sum = (Math.imul(sum, 31) + byte) >>> 0;
                    sums.push(sum);
                }}
                document.title = '{title}';
            }})(); 0"
        ));
        b.wait_title(title);
        b.js("sums.join()")
    };
    let before = memory_of(&[std::process::id()]);
    let expected: Vec<String> = (0..20).map(|n| sum(&script(n)).to_string()).collect();
    let expected = text(&expected.join(","));
    assert_eq!(load(&mut b, "first"), expected);
    b.settle();
    let more = memory_of(&[std::process::id()]) - before;
    let asked = server.seen.lock().unwrap().len();
    assert_eq!(load(&mut b, "again"), expected);
    // As a script, and only a part of it.
    b.js("const s = document.createElement('script'); s.src = '/7'; s.onload = () => document.title = 'ran';
        document.head.append(s); 0");
    b.wait_title("ran");
    assert_eq!(b.js("String(last) + f9('', 'abc')"), text("73"));
    b.js(
        "fetch('/8', { headers: { Range: 'bytes=9-18' } }).then(async r =>
        document.title = r.status + (await r.text())); 0",
    );
    b.wait_title(&format!("206{}", &script(8)[9..19]));
    assert_eq!(server.seen.lock().unwrap().len(), asked);
    assert!(more < 30, "{more} MB for 60 MB of scripts");
}

/// What the painter needed for shadows and blurs does not stay for ever (D-097).
fn spare_surfaces_go(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>ready</title><style>body { margin: 0; background: white } div { position: absolute; left: 0 }
            </style><div id=a></div><div id=b></div><div id=c></div><script>
            const put = (e, top, wide, high, color, blur) => e.style.cssText = `top: ${top}px; width: ${wide}px;
                height: ${high}px; background: ${color}; filter: blur(${blur}px)`;
            const show = n => { put(a, 0, 790 - n * 20, 300 - n * 7, `rgb(${n * 9} 0 0)`, 3);
                put(b, 310, 300 + n * 24, 60 + n * 6, 'green', 4); put(c, 320, 780 - n * 9, 250, 'blue', 2); };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("ready");
    let given_up = || paint::SURFACES_GIVEN_UP.load(Ordering::Relaxed);
    let show = |b: &mut Browser, n: u8| {
        b.js(&format!("show({n}); 0"));
        let seen = b.see(|at| at(100, 60));
        assert!(seen[0].abs_diff(n * 9) < 9 && seen[1] < 9, "{n}: {seen:?}");
    };
    let begin = Instant::now();
    let before = given_up();
    for n in 0..20 {
        show(&mut b, n);
    }
    // While pictures come, at most every ten seconds.
    let most = begin.elapsed().as_secs() / 10 + 1;
    assert!(given_up() - before <= most, "{} times", given_up() - before);
    let before = given_up();
    b.wait("the surfaces to go", |_| given_up() > before);
    // Nothing more happens while the page rests.
    let after = given_up();
    b.settle();
    b.settle();
    assert_eq!(given_up(), after);
    // Others are made at once.
    show(&mut b, 5);
}

/// A bitmap with two colors, the first on the left half. Small as a file, large when unpacked.
fn two_colors(width: u32, height: u32, colors: [[u8; 3]; 2]) -> Vec<u8> {
    let row = (width as usize).div_ceil(32) * 4;
    let mut file = b"BM".to_vec();
    let mut number = |n: u32| file.extend(n.to_le_bytes());
    number(62 + (row as u32 * height));
    let numbers = [0, 62, 40, width, height, 1 | 1 << 16, 0, 0, 0, 0, 2, 2];
    numbers.into_iter().for_each(number);
    for [r, g, b] in colors {
        file.extend([b, g, r, 0]);
    }
    let half = width as usize / 16;
    let line: Vec<u8> = (0..row).map(|i| if i < half { 0 } else { 255 }).collect();
    file.extend(line.repeat(height as usize));
    file
}

const EQUAL_PAGE: &str = "<title>ready</title><style>
    :root { --line: 1px; --dark: rgb(1 2 3) } * { background: transparent; border: 0; margin: 0; padding: 0 }
    .row { display: flex; padding: 4px; background: var(--none, transparent); border-bottom: var(--line) solid var(--dark) }
    .face { width: 40px; height: 40px; border-radius: 50%; background: var(--dark) }
    .text { position: relative; padding-left: 4px; overflow: hidden } .name { color: var(--dark); font-weight: bold }
    .later { margin-top: 4px } .loud { color: rgb(200 0 0) } @keyframes go { to { opacity: 0.5 } }
    </style><div id=all></div><script>
    const fill = count => all.innerHTML = Array.from({ length: count }, (_, i) =>
        `<div class=row><div class=face></div><div class=text><span class=name>Name ${i}</span> <span>today</span>
        <div class=later><span>Words</span></div><div class=later><button>up</button><button>down</button></div></div></div>`).join('');
    const look = (place, what) => [...document.querySelectorAll(place)].map(e => getComputedStyle(e)[what]);
    </script>";

/// Elements that look alike share their values, and can still change one by one (D-096).
fn equal_elements_share_their_values(dir: &Path) {
    let server = Server::start(|_| page("", EQUAL_PAGE));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    b.js("fill(4); 0");
    let changes = "(() => {
        const wrong = []; const is = (name, found, expected) => {
            if (found.join() !== expected) wrong.push(`${name}: ${found.join()}`); };
        const names = [...all.querySelectorAll('.name')], rows = [...all.children];
        is('at first', look('.name', 'color'), 'rgb(1, 2, 3),rgb(1, 2, 3),rgb(1, 2, 3),rgb(1, 2, 3)');
        names[1].style.color = 'rgb(9, 9, 9)';
        is('one', look('.name', 'color'), 'rgb(1, 2, 3),rgb(9, 9, 9),rgb(1, 2, 3),rgb(1, 2, 3)');
        names[2].className = 'name loud'; names[1].style.color = '';
        is('by class', look('.name', 'color'), 'rgb(1, 2, 3),rgb(1, 2, 3),rgb(200, 0, 0),rgb(1, 2, 3)');
        rows[3].style.setProperty('--dark', 'rgb(7, 7, 7)');
        is('by variable', look('.face', 'backgroundColor'), 'rgb(1, 2, 3),rgb(1, 2, 3),rgb(1, 2, 3),rgb(7, 7, 7)');
        is('and below', look('.name', 'color'), 'rgb(1, 2, 3),rgb(1, 2, 3),rgb(200, 0, 0),rgb(7, 7, 7)');
        rows[0].style.fontSize = '50px';
        is('what is inherited', look('.later', 'fontSize').slice(0, 4), '50px,50px,16px,16px');
        rows[2].style.animation = 'go 1ms forwards';
        rows[1].style.backgroundImage = 'url(/a.png)'; rows[2].style.backgroundImage = 'url(/b.png)';
        is('pictures', look('.row', 'backgroundImage').map(u => u.slice(-7)), 'none,a.png\\\"),b.png\\\"),none');
        return wrong.join('; '); })()";
    assert_eq!(b.js(changes), text(""));
    b.wait("the animation of one", |b| {
        b.js("look('.row', 'opacity').join()") == text("1,1,0.5,1")
    });

    // 60,000 elements took 246 MB before, and take 198 now.
    let page = [*page_processes().last().unwrap()];
    b.js("fill(0); 0");
    b.settle();
    let before = memory_of(&page);
    b.js("fill(3000); 0");
    b.settle();
    let more = memory_of(&page) - before;
    assert!(more < 100, "{more} MB for 30,000 elements");
}

/// A page with many small pictures keeps only their files (D-096).
fn small_pictures_leave_the_page(dir: &Path) {
    // 200 x 200 points, 156 KB each when they are unpacked. The file has two colors.
    let server = Server::listen(|mut stream: TcpStream, _| {
        let request = read_request(&mut stream);
        let answer = if request.contains(".bmp") {
            let number: u32 = request.split(['/', '.']).nth(1).unwrap().parse().unwrap();
            let colors = [[(number % 250) as u8, 200, 0], [0, 0, 250]];
            let file = two_colors(200, 200, colors);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/bmp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                file.len()
            );
            [head.as_bytes(), &file].concat()
        } else {
            page(
                "",
                "<title>start</title><style>body { margin: 0 } img { width: 40px }</style><div id=all></div>
                <canvas id=c width=200 height=200></canvas><script>const show = count => {
                all.innerHTML = Array.from({ length: count }, (_, n) => `<img src=/${n}.bmp>`).join(''); };
                const ready = () => [...document.images].filter(i => i.complete && i.naturalWidth).length;</script>",
            )
        };
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    b.settle();
    let page = [*page_processes().last().unwrap()];
    let before = memory_of(&page);
    b.js("show(600); 0");
    b.wait("the pictures", |b| b.js("String(ready())") == text("600"));
    b.settle();
    let more = memory_of(&page) - before;
    // Their pixels alone are 91 MB.
    assert!(more < 45, "{more} MB for 600 small pictures");
    // Scripts still get the pixels, and the screen shows them.
    let drawn = "(() => { const d = c.getContext('2d'); return [7, 33, 201].map(n => {
        d.drawImage(document.images[n], 0, 0); return [...d.getImageData(10, 10, 1, 1).data].slice(0, 3); }).join(';'); })()";
    assert_eq!(b.js(drawn), text("7,200,0;33,200,0;201,200,0"));
    assert_eq!(b.see(|at| at(5, 20))[..3], [0, 200, 0]);
}

/// Pages that the user left long ago do not stay in the memory (patch 64, D-074), unless loading
/// them again would lose something. Empty pages have no process of their own (patch 65).
fn old_pages_are_given_up(dir: &Path) {
    let server = Server::start(|path| {
        let title = path.trim_start_matches('/');
        page(
            "",
            &format!(
                "<title>{title}</title><form method=post action=/sent><input id=field name=a></form>"
            ),
        )
    });
    let mut b = Browser::start("standard", dir);
    let visit = |b: &mut Browser, title: &str| {
        let host = format!("{title}.test");
        b.engine
            .navigate(&b.tab, server.url(&host, &format!("/{title}")));
        b.wait_title(title);
    };
    let asked = |start: &str| {
        let requests = server.requests();
        requests.iter().filter(|r| r.starts_with(start)).count()
    };
    visit(&mut b, "one");
    b.settle();
    assert_eq!(
        page_processes().len(),
        1,
        "the site has the process of the empty page"
    );

    // The browser can ask a new tab at any moment. It never gets the answer of the empty page
    // about a site that has just taken its place (patch 66).
    for n in 0..20 {
        let old = b.tab.clone();
        b.tab = b
            .engine
            .open(server.url("asked.test", &format!("/{n}")), 1.0);
        b.wait_title(&n.to_string());
        assert_eq!(b.js("typeof window.field"), text("object"), "tab {n}");
        b.engine.closed(&b.tab);
        b.tab = old;
    }

    // Every page here is another site, and so another process.
    for title in ["two", "three", "four", "five", "six", "seven"] {
        visit(&mut b, title);
    }
    b.settle();
    assert_eq!(page_processes().len(), 5, "this page and the last four");
    // Going back to one of them is instant. An older one is loaded again.
    b.tab.go_back(1);
    b.wait_title("six");
    b.settle();
    assert_eq!(asked("GET /six "), 1);
    assert_eq!(asked("GET /two "), 1);
    b.tab.go_back(4);
    b.wait_title("two");
    assert_eq!(asked("GET /two "), 2);
    b.tab.go_forward(5);
    b.wait_title("seven");

    // A form that was sent must not be sent again, and typed words must not be lost.
    visit(&mut b, "typed");
    b.js("field.focus()");
    let key = Key::Character("x".into());
    let key = KeyboardEvent::from_state_and_key(KeyState::Down, key);
    b.tab.notify_input_event(InputEvent::Keyboard(key));
    b.wait("the letter", |b| b.js("field.value") == text("x"));
    visit(&mut b, "form");
    // Before the page is complete, the answer would take its place in the history.
    b.wait("the whole page", |b| {
        b.js("document.readyState") == text("complete")
    });
    b.js("document.forms[0].submit()");
    b.wait_title("sent");
    for title in ["a", "b", "c", "d", "e", "f"] {
        visit(&mut b, title);
    }
    b.settle();
    assert_eq!(page_processes().len(), 7, "the last five, and these two");
    b.tab.go_back(6);
    b.wait_title("sent");
    assert_eq!(asked("POST /sent "), 1);
    b.tab.go_back(2);
    b.wait_title("typed");
    assert_eq!(b.js("field.value"), text("x"));
    assert_eq!(asked("GET /typed "), 1);

    // Closing the tab gives up all of them.
    b.tab = b.engine.open(server.url("last.test", "/last"), 1.0);
    b.wait_title("last");
    b.settle();
    assert_eq!(page_processes().len(), 1);
    b.close();
}

/// A feed that never ends must not fill the memory with pictures that nobody sees
/// (patches 56 and 57, D-072).
fn far_pictures_leave_the_memory(dir: &Path) {
    const COUNT: u8 = 40;
    let colors = |n: u8| [[200, n * 6, 0], [0, n * 6, 200]];
    let server = Server::listen(move |mut stream: TcpStream, seen| {
        let request = read_request(&mut stream);
        let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
        let bitmap = match path.trim_start_matches('/').strip_suffix(".bmp") {
            Some("photo") => Some(two_colors(8000, 6000, colors(20))),
            Some(n) => Some(two_colors(1600, 1200, colors(n.parse().unwrap()))),
            None => None,
        };
        let answer = match bitmap {
            Some(file) => {
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/bmp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    file.len()
                );
                [head.as_bytes(), &file].concat()
            }
            None => page(
                "",
                "<title>loading</title><style>body { margin: 0 } img { display: block; width: 800px; height: 600px }</style>
                <div id=all></div><canvas id=c width=20 height=20></canvas><script>
                all.innerHTML = Array.from({ length: +location.search.slice(1) }, (_, n) => `<img src=/${n}.bmp>`).join('');
                onload = () => document.title = 'loaded';
                </script>",
            ),
        };
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    // What the browser and the page take, in MB. The pictures alone would be 293 in each.
    let memory = || [vec![std::process::id()], page_processes()].map(|ids| memory_of(&ids));
    let few = |when: &str, empty: [i64; 2]| {
        let now = memory();
        assert!(
            now[0] - empty[0] < 270 && now[1] - empty[1] < 100,
            "{empty:?} MB without pictures, {when} {now:?} MB"
        );
    };
    b.engine.navigate(&b.tab, server.url("plain.test", "/?0"));
    b.wait_title("loaded");
    let empty = memory();
    b.engine.navigate(&b.tab, server.url("plain.test", "/?40"));
    b.wait("the pictures", |b| {
        b.js("document.title + document.images.length") == text("loaded40")
    });

    let both =
        |b: &mut Browser| b.see(|at| [at(200, 300), at(600, 300)].map(|[r, g, b, _]| [r, g, b]));
    let show = |b: &mut Browser, what: &str, expected: [[u8; 3]; 2]| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let now = both(b);
            if now == expected {
                return;
            }
            assert!(Instant::now() < end, "{what}: {now:?} and not {expected:?}");
        }
    };
    show(&mut b, "the first", colors(0));
    b.settle();
    few("first", empty);

    // Down and up again, by the page and in jumps.
    for n in [3, 9, 20, COUNT - 1, 30, 1, 0] {
        b.js(&format!("scrollTo(0, {n} * 600); 0"));
        show(&mut b, &format!("picture {n}"), colors(n));
        // The next ones are there before the user is.
        let next = if n == COUNT - 1 { n - 1 } else { n + 1 };
        b.settle();
        b.js(&format!("scrollTo(0, {next} * 600); 0"));
        assert_eq!(both(&mut b), colors(next), "beside {n}");
    }
    few("later", empty);

    // The page still has every pixel, also of a picture that the browser gave up.
    let drawn = "const x = c.getContext('2d'); x.drawImage(all.children[39], 1590, 0, 10, 10, 0, 0, 20, 20);
        [...x.getImageData(5, 5, 1, 1).data, all.children[39].naturalWidth].join()";
    assert_eq!(b.js(drawn), text("0,234,200,255,1600"));

    // A border cuts the picture by its own pixels.
    b.js("scrollTo(0, 0); all.innerHTML = '<div style=\"width: 0; height: 200px; border: 400px solid; border-width: 0 400px; border-image: url(/39.bmp) 0 800\"></div>'; 0");
    b.wait("the border", |b| {
        b.see(|at| [at(200, 100), at(600, 100)].map(|[r, g, b, _]| [r, g, b])) == colors(39)
    });

    // A photo that is much larger than it is shown, 183 MB with all its pixels.
    b.js("all.innerHTML = '<img id=photo src=/photo.bmp>'; photo.onload = () => document.title = 'photo'; 0");
    b.wait_title("photo");
    show(&mut b, "the photo", colors(20));
    assert_eq!(b.js("photo.naturalWidth"), JSValue::Number(8000.0));
    // As soon as it is shown larger, it gets the pixels that it needs: the edge is sharp.
    b.js("photo.style.width = '8000px'; photo.style.height = '6000px'; scrollTo(3600, 0); 0");
    b.wait("all its pixels", |b| {
        b.see(|at| [at(399, 300), at(400, 300)].map(|[r, g, b, _]| [r, g, b])) == colors(20)
    });
}

/// Many sites make icons from a color and a mask, for example Wikipedia (patch 28, D-062).
fn masks_cut_out_shapes(dir: &Path) {
    let left = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='40'><path d='M0 0h20v40H0z'/></svg>";
    let server = Server::start(move |path| {
        match path {
        "/left.svg" => page("Content-Type: image/svg+xml\r\n", left),
        "/missing.svg" => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        _ => page(
            "",
            "<title>start</title><style>
            body { margin: 0 }
            #box { width: 40px; height: 40px; background: red; box-sizing: border-box }
            #box div { height: 40px; background: blue }
            </style><div id=place></div><script>
            const picture = inside => `url(\"data:image/svg+xml,${encodeURIComponent(
                `<svg xmlns='http://www.w3.org/2000/svg' width='40' height='40'>${inside}</svg>`)}\")`;
            const left = 'linear-gradient(90deg, #000 50%, transparent 50%)';
            const top_ = 'linear-gradient(#000 50%, transparent 50%)';
            const all = 'linear-gradient(#000 0 0)';
            const show = (style, inside = '') => {
                place.innerHTML = `<div id=box>${inside}</div>`;
                box.style.cssText = style;
            };
            </script>",
        ),
    }
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // The four quarters of the box: red, blue, half, or nothing.
    let quarters = |b: &mut Browser, width: u32| -> String {
        b.see(move |at| {
            [(5, 5), (width - 5, 5), (5, 35), (width - 5, 35)]
                .map(|(x, y)| match at(x, y) {
                    [255, 0, 0, _] => 'r',
                    [0, 0, 255, _] => 'b',
                    [255, 126..=129, 126..=129, _] => 'h',
                    [255, 255, 255, _] => '.',
                    _ => '?',
                })
                .iter()
                .collect()
        })
    };
    for (name, style, expected) in [
        ("nothing", "", "rrrr"),
        ("none", "mask: none", "rrrr"),
        (
            "picture",
            "mask: ${picture('<path d=\"M0 0h20v40H0z\"/>')}",
            "r.r.",
        ),
        ("old name", "-webkit-mask-image: ${left}", "r.r."),
        ("server", "mask-image: url(/left.svg)", "r.r."),
        ("missing", "mask-image: url(/missing.svg)", "...."),
        (
            "place",
            "mask: ${all} right bottom / 20px 20px no-repeat",
            "...r",
        ),
        ("rows", "mask: ${all} 0 0 / 20px 20px repeat-x", "rr.."),
        (
            "smaller",
            "mask: ${picture('<path d=\"M0 0h20v40H0z\"/>')} 0 0 / 20px 20px no-repeat",
            "r...",
        ),
        ("half", "mask: linear-gradient(rgb(0 0 0 / .5) 0 0)", "hhhh"),
        (
            "circle",
            "mask: radial-gradient(circle at 0 0, #000 20px, transparent 20px)",
            "r...",
        ),
        (
            "angle",
            "mask: conic-gradient(#000 25%, transparent 25%)",
            ".r..",
        ),
        (
            "inner box",
            "padding: 20px 0 0 20px; mask: ${all} content-box",
            "...r",
        ),
        ("both", "mask: ${left}, ${top_}", "rrr."),
        (
            "common",
            "mask: ${left}, ${top_}; mask-composite: intersect",
            "r...",
        ),
        (
            "first only",
            "mask: ${left}, ${top_}; mask-composite: subtract",
            "..r.",
        ),
        (
            "one of them",
            "mask: ${left}, ${top_}; mask-composite: exclude",
            ".rr.",
        ),
        (
            "one layer",
            "mask: ${left}; mask-composite: intersect",
            "r.r.",
        ),
        (
            "light",
            "mask: linear-gradient(90deg, #fff 50%, #000 50%); mask-mode: luminance",
            "r.r.",
        ),
        // Not supported, so the box stays whole instead of disappearing.
        ("in the page", "mask: url(#somewhere)", "rrrr"),
    ] {
        b.js(&format!("show(`{style}`); 0"));
        assert_eq!(quarters(&mut b, 40), expected, "{name}");
    }

    // Everything inside is cut too, as one: half of blue over red has no red.
    b.js("show(`mask: ${left}`, '<div></div>'); 0");
    assert_eq!(quarters(&mut b, 40), "b.b.");
    b.js("show('mask: linear-gradient(rgb(0 0 0 / .5) 0 0)', '<div></div>'); 0");
    let mixed = b.see(|at| at(20, 20));
    assert!(mixed[0].abs_diff(128) < 3 && mixed[2] == 255, "{mixed:?}");
    // What is cut away can still be clicked.
    b.js("show(`mask: ${left}`); 0");
    assert_eq!(
        b.js("document.elementFromPoint(35, 5).id + ' ' + CSS.supports('mask-image', 'none')"),
        text("box true")
    );
    // The mask goes with the size of the box, and changes by a script.
    b.js("box.style.width = '100px'; 0");
    assert_eq!(quarters(&mut b, 100), "r.r.");
    assert_eq!(b.see(|at| (at(48, 20)[1], at(52, 20)[1])), (0, 255));
    for step in 0..12 {
        let (style, expected) = [("${left}", "r.r."), ("${top_}", "rr..")][step % 2];
        b.js(&format!(
            "box.style.width = '{}px'; box.style.mask = `{style}`; 0",
            60 + step
        ));
        assert_eq!(quarters(&mut b, 60 + step as u32), expected, "step {step}");
    }
    b.js("box.style.mask = 'none'; 0");
    assert_eq!(quarters(&mut b, 71), "rrrr");
}

/// Mistakes that put parts of real pages into the wrong place (patches 30 to 33 and 42, D-064).
/// Edge puts every one of these boxes where it is expected here.
fn boxes_lie_as_in_other_browsers(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0; font: 16px/24px Consolas }
            #place { position: relative; width: 60px }
            b { display: inline-block; vertical-align: top; width: 40px; height: 20px }
            .column { display: flex; flex-direction: column }
            p, input { margin: 0; border: 0; padding: 0; font: 16px/18px Consolas }
            .row { display: flex; float: left }
            </style><div id=place></div><script>
            const three = '<b></b><wbr><b></b><wbr><b></b>';
            // Where the boxes with the class x are: from the left, from the top, how wide and high.
            const lie = html => {
                place.innerHTML = html;
                return [...place.querySelectorAll('.x')].map(e => {
                    const r = e.getBoundingClientRect();
                    return [r.x, r.y, r.width, r.height].map(Math.round).join(' ');
                }).join(' | ');
            };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    for (name, html, expected) in [
        // A row that is as wide as its content must not take more than there is.
        (
            "beside an empty one",
            "<div class='row x' style='min-width: 100%'><div class=x>${three}</div><p></p></div>",
            "0 0 60 72 | 0 0 60 72",
        ),
        (
            "beside a narrow one",
            "<div class='row x'><div class=x>${three}</div><p style='padding: 0 5px'></p></div>",
            "0 0 60 72 | 0 0 50 72",
        ),
        (
            "that does not shrink",
            "<div class='row x'><div class=x style='flex: none'>${three}</div></div>",
            "0 0 60 24 | 0 0 120 24",
        ),
        // What is wider than the place moves what follows below it, but not a box without one.
        (
            "after a wide float",
            "<i class=x style='float: left; width: 80px; height: 40px'></i>
             <a class=x style='position: absolute; width: 10px; height: 10px'></a>",
            "0 0 80 40 | 80 0 10 10",
        ),
        // A list in a low panel gets the room that is left, and scrolls, as playlists of YouTube
        // (patch 42).
        (
            "in a low panel",
            "<div class='column x' style='max-height: 200px'><div class='column x' style='overflow: hidden'>
                <p class=x style='flex: none; height: 20px'></p>
                <div class=x style='overflow: auto'><i style='display: block; height: 500px'></i></div></div></div>",
            "0 0 60 200 | 0 0 60 200 | 0 0 60 20 | 0 20 60 180",
        ),
    ] {
        assert_eq!(b.js(&format!("lie(`{html}`)")), text(expected), "{name}");
    }
    // The words beside a high field are at its middle, whether there is something in it or not.
    for field in ["value=a", "", "placeholder=a"] {
        let off = b.js(&format!(
            "lie(`<div style='width: 300px'><span class=x>a</span><input class=x {field}
                style='height: 60px; width: 50px'></div>`);
            var [word, field_] = [...place.querySelectorAll('.x')].map(e => e.getBoundingClientRect());
            String(Math.abs((word.y + word.height / 2) - (field_.y + field_.height / 2)) <= 3)"
        ));
        assert_eq!(off, text("true"), "a field with '{field}'");
    }
    // A cell of a table keeps its text in the middle when the text changes (patch 47).
    let cell = "place.innerHTML = `<table style='border-spacing: 0'><tr>
            <td style='height: 60px; padding: 0'><b id=inside>a</b></table>`;
        var before = inside.getBoundingClientRect().y;
        inside.textContent = 'c d';
        String(before > 10 && inside.getBoundingClientRect().y === before)";
    assert_eq!(b.js(cell), text("true"));
    // How narrow a row of links can be in which no line may break, and how high it is then
    // (patches 54 and 55). The list is the one at the end of most pages of Wikipedia.
    let list = "<ul style='margin: 0; padding: 0'><li class='in dot'><a class=n>aa bb</a></li>
        <li class='in dot'><a class=n>cc dd</a></li> <li class=in><a class=n>ee</a></li></ul>";
    let icon = "<i style='display: inline-block; width: 30px; height: 9px'></i>";
    for (html, expected) in [
        ("<a class=n>aa bb</a> <a class=n>cc dd</a>", "44 40"),
        (list, "62 60"),
        ("aa <bdi>bb</bdi> <bdi>cc</bdi>", "18 60"),
        (
            "<div dir=rtl><bdi>\u{5d0}\u{5d1}</bdi> <bdi>\u{5d2}\u{5d3}</bdi></div>",
            "15 40",
        ),
        ("<a class=n><u>aa-</u></a><a class=n><u>bb</u></a>", "26 40"),
        (
            "<a class=n>${icon} aa</a><a class=n>${icon} bb</a>",
            "56 40",
        ),
        // A space belongs to the box that it is in, but one after it is in the row.
        ("<a class=n>aa bb </a><a class=n>cc dd</a>", "97 20"),
        ("<a class=n>aa bb </a> <a class=n> cc dd</a>", "44 40"),
        ("<a class=n>aa bb</a>&nbsp;<a class=n>cc dd</a>", "97 20"),
    ] {
        let row = b.js(&format!(
            "var icon = `{icon}`;
            place.innerHTML = `<style>.n {{ white-space: nowrap }} .in {{ display: inline }}
                .dot::after {{ content: '\\\\a0 \u{b7} '; font-weight: bold }}</style>
                <div style='width: min-content; font: 16px/20px Consolas'>{html}</div>`;
            var r = place.lastChild.getBoundingClientRect();
            Math.round(r.width) + ' ' + Math.round(r.height)"
        ));
        assert_eq!(row, text(expected), "{html}");
    }
    // The same after a script forbids the breaks in a box, and allows them again.
    let switched = "place.innerHTML = `<div style='width: min-content; font: 16px/20px Consolas'><u>aa </u>bb</div>`;
        var row = place.firstChild, wide = () => Math.round(row.getBoundingClientRect().width);
        var seen = [wide()];
        for (const rule of ['nowrap', 'normal']) {
            row.firstChild.style.whiteSpace = rule;
            seen.push(wide());
        }
        seen.join()";
    assert_eq!(b.js(switched), text("18,44,18"));
    // What stands at which end of a reversed row or column (patch 48).
    for (direction, value, expected) in [
        ("row-reverse", "flex-start", "80,60"),
        ("row-reverse", "flex-end", "20,0"),
        ("row-reverse", "start", "20,0"),
        ("row-reverse", "end", "80,60"),
        ("row-reverse", "left", "20,0"),
        ("row-reverse", "right", "80,60"),
        ("column-reverse", "flex-start", "80,60"),
        ("column-reverse", "end", "80,60"),
        ("row", "flex-start", "0,20"),
        ("row", "end", "60,80"),
    ] {
        let row = b.js(&format!(
            "place.innerHTML = `<div style='display: flex; width: 100px; height: 100px;
                flex-direction: ${{'{direction}'}}; justify-content: {value}'>${{
                '<i style='.concat(`\"flex: none; width: 20px; height: 20px\"></i>`).repeat(2)}}</div>`;
            [...place.querySelectorAll('i')].map(e => e.getBoundingClientRect())
                .map(r => Math.round('{direction}'.startsWith('row') ? r.x : r.y - place.offsetTop)).join()"
        ));
        assert_eq!(row, text(expected), "{direction} with {value}");
    }
    // Pages without a doctype: how far they can scroll, and where the body and the box are
    // (patch 49).
    for (html, expected) in [
        ("<p class=x>a", "0 | 8 276 | 8 20"),
        ("<!doctype html><p class=x>a", "0 | 16 20 | 16 20"),
        ("a<p class=x>b", "0 | 8 276 | 44 20"),
        ("<p class=x style='margin: 9px 0'>a", "0 | 9 282 | 9 20"),
        (
            "<div class=x style='margin: 30px 0'>a</div>",
            "0 | 30 240 | 30 20",
        ),
        (
            "<div class=x style='height: 290px; margin: 40px 0'>a</div>",
            "70 | 40 290 | 40 290",
        ),
        ("<body style='margin: 0'><p class=x>a", "0 | 0 284 | 0 20"),
        (
            "<body style='min-height: 400px'><p class=x>a",
            "116 | 8 400 | 8 20",
        ),
        (
            "<div style='float: left; height: 500px'>a</div><div class=x style='margin: 20px 0'>a</div>",
            "220 | 20 260 | 20 20",
        ),
        (
            "<table cellspacing=0 cellpadding=0><td class=x><p>a",
            "0 | 8 284 | 8 20",
        ),
        (
            "<table cellspacing=0 cellpadding=0><td class=x>a<p>b",
            "0 | 8 284 | 8 56",
        ),
        (
            "<table cellspacing=0 cellpadding=0><td class=x><p></p>a",
            "0 | 8 284 | 8 20",
        ),
    ] {
        let page = b.js(&format!(
            "place.innerHTML = '<iframe style=\"border: 0; width: 400px; height: 300px\"></iframe>';
            var frame = place.firstChild, inside = frame.contentDocument;
            inside.open();
            inside.write(`{html}`.replace(/^(<!doctype html>)?/, '$1<style>* {{ font: 16px/20px Consolas }}</style>'));
            inside.close();
            [
                String(inside.documentElement.scrollHeight - frame.contentWindow.innerHeight),
                ...[inside.body, inside.querySelector('.x')].map(e => e.getBoundingClientRect())
                    .map(r => `${{Math.round(r.y)}} ${{Math.round(r.height)}}`),
            ].join(' | ')"
        ));
        assert_eq!(page, text(expected), "{html}");
    }
    // Text before the first paragraph gives it its margin back.
    let first = "inside.open();
        inside.write('<style>* { font: 16px/20px Consolas }</style><p>a');
        inside.close();
        var p = inside.querySelector('p'), y = () => p.getBoundingClientRect().y;
        var seen = [y()];
        inside.body.prepend('b');
        seen.push(y());
        inside.body.firstChild.remove();
        seen.push(y());
        seen.join()";
    assert_eq!(b.js(first), text("8,44,8"));
    // An icon that was copied out of a template has the size of its place.
    let icon = "var t = document.createElement('template');
        t.innerHTML = `<svg viewBox='0 0 24 12'></svg>`;
        place.innerHTML = `<span id=around style='display: block; width: 20px'></span>`;
        around.append(t.content.cloneNode(true));
        var r = around.firstChild.getBoundingClientRect();
        `${r.width} ${r.height}`";
    assert_eq!(b.js(icon), text("20 10"));
}

/// Icons that are drawn somewhere else in the page, as on Myntra and Microsoft (patches 33, 35
/// and 36, D-064).
fn shared_icons_are_drawn(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0; color: #f00; fill: #f00 }
            svg { display: block; width: 40px; height: 40px; fill: currentcolor }
            #place { height: 40px }
            .part { fill: #00f }
            </style><div id=place></div><div id=other></div><script>
            const shape = 'd=\"M0 0h40v40H0z\"';
            const show = inside => place.innerHTML = `<svg viewBox='0 0 40 40'>${inside}</svg>`;
            const icon = inside => `<svg style='position: absolute; width: 0; height: 0'><defs>
                <symbol id=icon viewBox='0 0 40 40'>${inside}</symbol></defs></svg>`;
            const steps = {
                older: () => { other.innerHTML = icon(`<path ${shape}/>`); show(`<use xlink:href='#icon'/>`) },
                later: () => {
                    other.innerHTML = '';
                    show(`<use href='#icon'/>`);
                    setTimeout(() => other.innerHTML = icon(`<path ${shape}/>`), 50);
                },
                nested: () => {
                    other.innerHTML = icon(`<use href='#inner'/>`) + `<svg style='display: none'><g id=inner>
                        <path ${shape}/></g></svg>`;
                    show(`<use href='#icon'/>`);
                },
                classes: () => { other.innerHTML = icon(`<path class=part ${shape}/>`); show(`<use href='#icon'/>`) },
                unsized: () => {
                    other.innerHTML = icon(`<path d='M10 10h20v20H10z'/>`);
                    place.innerHTML = `<svg><use href='#icon'/></svg>`;
                },
                resized: () => {
                    other.innerHTML = icon(`<path d='M4 4h8v8H4z'/>`);
                    place.innerHTML = `<svg><use href='#icon'/></svg>`;
                    setTimeout(() => place.firstChild.style.cssText = 'width: 100px; height: 100px', 200);
                },
            };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    for (step, expected) in [
        ("older", "red"),
        ("later", "red"),
        ("nested", "red"),
        ("classes", "blue"),
        ("unsized", "red"),
        ("resized", "red"),
    ] {
        b.js(&format!("place.innerHTML = ''; steps.{step}(); 0"));
        b.wait(step, |b| b.color() == expected);
    }
    // Pages ask whether something is a script in a drawing. Without the name that was an error.
    assert_eq!(
        b.js("String(document.createElementNS('http://www.w3.org/2000/svg', 'script') instanceof SVGScriptElement)"),
        text("true")
    );
}

/// Icons in a file of their own, `icons.svg#name`, as the logo of a popular site (patch 103, D-101).
fn icons_come_from_files(dir: &Path) {
    const ICONS: &str = "<?xml version='1.0'?><!DOCTYPE svg><svg xmlns='http://www.w3.org/2000/svg'
        xmlns:xlink='http://www.w3.org/1999/xlink' onload='parent.ran = ran = 1'>
        <script>parent.ran = ran = 1</script><script href='/spy.js'/>
        <style>@import '/spy.css'; .part { fill: #00f } .late { fill: #f00 !important }</style>
        <image id='spy' href='/spy.png' width='40' height='40'/>
        <image href='/spy.png' width='40' height='40'/>
        <linearGradient id='paint'><stop stop-color='#00f'/></linearGradient>
        <symbol id='page' viewBox='0 0 40 40'><path fill='currentColor' d='M0 0h40v40H0z'/></symbol>
        <symbol id='class' viewBox='0 0 40 40'><path class='part' d='M0 0h40v40H0z'/></symbol>
        <symbol id='important' viewBox='0 0 40 40'><path class='part late' style='fill: #00f' d='M0 0h40v40H0z'/></symbol>
        <symbol id='paints' viewBox='0 0 40 40'><path style='fill: url(&quot;#paint&quot;)' d='M0 0h40v40H0z'/></symbol>
        <symbol id='nested' viewBox='0 0 40 40'><use xlink:href='#page'/><script>parent.ran = ran = 1</script></symbol>
        <symbol id='outside' viewBox='0 0 40 40'><use href='/other.svg#page'/><image href='/spy.png' width='40' height='40'/></symbol>
        <symbol id='a &amp; b' viewBox='0 0 40 40'><path fill='currentColor' d='M0 0h40v40H0z'/></symbol>
        </svg>";
    let server = Server::start(|path| {
        let answer = |status: &str, kind: &str, body: &str| {
            format!(
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .into_bytes()
        };
        let drawing = "image/svg+xml; charset=utf-8";
        match path {
            "/icons.svg" | "/other.svg" => answer("200 OK", drawing, ICONS),
            "/late.svg" => {
                thread::sleep(Duration::from_secs(2));
                answer("200 OK", "text/xml", ICONS)
            }
            "/missing.svg" => answer("404 Not Found", drawing, ICONS),
            "/kind.svg" => answer("200 OK", "text/plain", ICONS),
            "/broken.svg" => answer("200 OK", drawing, &ICONS.replace("</svg>", "")),
            _ if path.starts_with("/moved.svg?") => {
                let port = &path["/moved.svg?".len()..];
                let status = format!("302 Found\r\nLocation: http://other.test:{port}/icons.svg");
                answer(&status, drawing, "")
            }
            _ => page(
                if path == "/strict" {
                    "Content-Security-Policy: img-src 'none'\r\n"
                } else {
                    ""
                },
                "<!doctype html><title>start</title><style>
                body { margin: 0; color: #f00 }
                svg { float: left; width: 40px; height: 40px; fill: #0f0 }
                .part { fill: #f00 }
                </style><div id=place></div>
                <svg style='position: absolute; width: 0; height: 0'><linearGradient id=paint>
                <stop stop-color=red /></linearGradient><symbol id=page viewBox='0 0 40 40'>
                <path fill=#00f d='M0 0h40v40H0z'/></symbol></svg><script>
                const show = (...all) => place.innerHTML = all.map(address =>
                    `<svg viewBox='0 0 40 40'><use href='${address}'/></svg>`).join('');
                </script>",
            ),
        }
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let old = "place.innerHTML = `<svg><use xlink:href='icons.svg#page'/></svg>`";
    for (step, expected) in [
        ("show('/icons.svg#page')", "red"),
        // The color of the page, also if it changes.
        ("place.style.color = '#00f'", "blue"),
        ("place.style.color = ''", "red"),
        // The styles and the ids of the file count in it, and not those of the page.
        ("show('icons.svg#class')", "blue"),
        ("show('icons.svg#important')", "red"),
        ("show('icons.svg#paints')", "blue"),
        ("show('icons.svg#nested')", "red"),
        // A part of this page that is named with the address of the page.
        ("show('/#page')", "blue"),
        ("show('icons.svg#a%20&amp;%20b')", "red"),
        ("show('#page')", "blue"),
        (old, "red"),
    ] {
        b.js(&format!("{step}; 0"));
        b.wait(step, |b| b.color() == expected);
    }
    // All of them took the file once.
    let asked = |server: &Server, path: &str| {
        let line = format!("GET {path} ");
        let requests = server.requests();
        requests.iter().filter(|r| r.starts_with(&line)).count()
    };
    assert_eq!(asked(&server, "/icons.svg"), 1);

    // An icon whose file needs long comes later, and the rest of the page does not wait for it.
    b.js("show('late.svg#page', 'icons.svg#page'); 0");
    let two = |b: &mut Browser| b.see(|at| [at(20, 20), at(60, 20)].map(color));
    b.wait("the icon beside it", |b| b.color_at_now(60) == "red");
    assert_eq!(b.color_at_now(20), "another color");
    b.wait("the late icon", |b| two(b) == ["red", "red"]);

    // These stay empty. The last one shows that the others had their time.
    let other = server.url("other.test", "/icons.svg#page");
    let moved = format!("/moved.svg?{}", server.port);
    b.js(&format!(
        "show('{other}', '{moved}#page', 'missing.svg#page', 'kind.svg#page', 'broken.svg#page',
            'icons.svg#nobody', 'icons.svg', 'icons.svg#spy', 'icons.svg#outside',
            'data:image/svg+xml,<svg/>#page', 'icons.svg#page'); 0"
    ));
    b.settle();
    let seen = b.see(|at| (0..11).map(|n| at(n * 40 + 20, 20)).collect::<Vec<_>>());
    assert_eq!(seen[..10], [[255; 4]; 10]);
    assert_eq!(color(seen[10]), "red");
    for path in [&*moved, "/missing.svg", "/kind.svg", "/broken.svg"] {
        assert_eq!(asked(&server, path), 1, "{path}");
    }
    for path in ["/spy.js", "/spy.css", "/spy.png", "/other.svg"] {
        assert_eq!(asked(&server, path), 0, "{path}");
    }
    assert_eq!(asked(&server, "/icons.svg"), 1);
    assert_eq!(b.js("typeof ran"), text("undefined"));

    // What the page forbids for its pictures holds for these files too.
    b.engine
        .navigate(&b.tab, server.url("strict.test", "/strict"));
    b.wait("the strict page", |b| {
        b.tab.url().is_some_and(|url| url.path() == "/strict")
            && b.js("typeof show") == text("function")
    });
    b.js("show('icons.svg#page'); 0");
    b.settle();
    assert_eq!(b.pixel(), [255; 4]);
    assert_eq!(asked(&server, "/icons.svg"), 1);
}

/// Arrows that a site cuts out of a square were squares, as on IMDb (patch 102, D-100).
fn polygons_cut_boxes(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>ready</title><style>body { margin: 0 } #box { width: 40px; height: 40px;
            background: #f00 } #box div { width: 40px; height: 80px; background: #00f; position: relative; top: 20px }
            </style><div style='display: flow-root' id=place></div>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    // The middle of the four sides, and the middle itself.
    for (style, inside, expected) in [
        ("", "", "rrrrr"),
        (
            "clip-path: polygon(0 100%, 50% 50%, 100% 100%)",
            "",
            "..r..",
        ),
        (
            "clip-path: polygon(50% 0, 100% 50%, 50% 100%, 0 50%)",
            "",
            "rrrrr",
        ),
        (
            "clip-path: polygon(0 0, 50% 0, 50% 100%, 0 100%)",
            "",
            "r.rrr",
        ),
        (
            "clip-path: polygon(evenodd, 0 0, 40px 0, 40px 40px, 0 40px, 0 0, 10px 10px, 30px 10px, 30px 30px, 10px 30px, 10px 10px)",
            "",
            "rrrr.",
        ),
        // What is inside the box is cut with it.
        (
            "clip-path: polygon(0 50%, 100% 50%, 100% 100%, 0 100%)",
            "<div></div>",
            ".bbb.",
        ),
        ("clip-path: polygon(0 0, 0 0, 0 0)", "", "....."),
        // As before.
        ("clip-path: inset(0 20px 0 0)", "", "r.rrr"),
    ] {
        b.js(&format!(
            "place.innerHTML = `<div id=box style='{style}'>{inside}</div>`; 0"
        ));
        b.wait(style, |b| {
            let seen = b.see(|at| {
                [(18, 2), (37, 20), (18, 37), (2, 20), (18, 18)]
                    .map(|(x, y)| match at(x, y) {
                        [255, 0, 0, _] => 'r',
                        [0, 0, 255, _] => 'b',
                        [255, 255, 255, _] => '.',
                        _ => '?',
                    })
                    .iter()
                    .collect::<String>()
            });
            seen == expected
        });
    }
    let none = "[document, document.body, document.body.attachShadow({mode: 'open'})]
        .map(at => at.getAnimations().length).join()";
    assert_eq!(b.js(none), text("0,0,0"));
}

/// A page for animations by scripts, and how it answers questions about them (D-102).
struct Mover {
    b: Browser,
    _server: Server,
}

impl Mover {
    fn start(dir: &Path) -> Self {
        let server = Server::start(|_| {
            page(
                "",
                "<!doctype html><title>ready</title><style>
                html { background: white } body { margin: 0 }
                #box { position: absolute; left: 10px; top: 10px; width: 20px; height: 20px; background: red }
                #gone { display: none }
                #pseudo::before { content: 'x'; opacity: 0.5 }
                </style><div id=box></div><div id=other></div><div id=gone></div><div id=pseudo></div><div id=drawing></div>
                <script>
                const box = document.getElementById('box');
                const round = x => String(+(+x).toFixed(3));
                const style = (name, of = box) => getComputedStyle(of)[name];
                // What the opacity is at each of these times.
                const at = (times, options, frames = {opacity: [0, 1]}) => {
                    const a = box.animate(frames, options);
                    a.pause();
                    const seen = times.map(t => (a.currentTime = t, round(style('opacity'))));
                    a.cancel();
                    return seen.join(' ');
                };
                // The same for where the box is.
                const way = (frames, times, options = 100) => {
                    const a = box.animate(frames, options);
                    a.pause();
                    const seen = times.map(t => (a.currentTime = t, round(new DOMMatrix(style('transform')).e)));
                    a.cancel();
                    return seen.join(' ');
                };
                const error = f => { try { f(); return 'none' } catch (e) { return e.name } };
                var log = '';
                // Waits for what comes later, and for the events of the next picture.
                const later = async f => {
                    log = '';
                    try { await f() } catch (e) { log += ' failed: ' + e }
                    await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
                    for (const a of document.getAnimations()) a.cancel();
                    log += ' end';
                };
                </script>",
            )
        });
        let mut b = Browser::start("standard", dir);
        b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
        b.wait_title("ready");
        Self { b, _server: server }
    }

    #[track_caller]
    fn says(&mut self, cases: &[(&str, &str)]) {
        for (script, expected) in cases {
            let said = self.b.js(&format!("String({script})"));
            assert_eq!(said, text(expected), "{script}");
        }
    }

    /// For scripts that wait. Each writes what happens into `log`.
    #[track_caller]
    fn logs(&mut self, cases: &[(&str, &str)]) {
        for (script, expected) in cases {
            self.b.js(&format!("later(async () => {{ {script} }}); 0"));
            let begin = Instant::now();
            let mut said = self.b.js("log");
            while !matches!(&said, JSValue::String(log) if log.ends_with(" end"))
                && begin.elapsed() < Duration::from_secs(10)
            {
                self.b.turn();
                said = self.b.js("log");
            }
            assert_eq!(said, text(&format!("{expected} end")), "{script}");
        }
    }
}

/// `Element.animate` with each way to write keyframes, and the values between them (patch 104, D-102).
fn scripts_move_elements(dir: &Path) {
    let mut m = Mover::start(dir);
    m.says(&[
        // A list, an object of lists, and one that only says where it goes.
        ("at([0, 25, 100], 100, [{opacity: 0}, {opacity: 1}])", "0 0.25 1"),
        ("at([0, 25], 100)", "0 0.25"),
        ("at([0, 50], 100, {opacity: 0})", "1 0.5"),
        ("at([0, 50], 100, [{opacity: 0}])", "1 0.5"),
        ("at([0, 50], 100, {opacity: [0]})", "1 0.5"),
        // Places that are given, and those between them.
        (
            "way([{transform: 'none'}, {transform: 'translateX(10px)', offset: 0.2},
                {transform: 'translateX(50px)'}, {transform: 'translateX(100px)'}], [10, 20, 60, 80])",
            "5 10 50 75",
        ),
        (
            "way({transform: ['none', 'translateX(10px)', 'translateX(100px)'], offset: [0, 0.1]}, [5, 10, 55])",
            "5 10 55",
        ),
        (
            "JSON.stringify(new KeyframeEffect(box, {left: ['1px', '2px', '3px'], opacity: [0, 1],
                easing: ['ease-in', 'linear'], marginTop: '1px'}, 1).getKeyframes())",
            r#"[{"composite":"auto","computedOffset":0,"easing":"ease-in","offset":null,"left":"1px","opacity":"0"},{"composite":"auto","computedOffset":0.5,"easing":"linear","offset":null,"left":"2px"},{"composite":"auto","computedOffset":1,"easing":"ease-in","offset":null,"left":"3px","opacity":"1","marginTop":"1px"}]"#,
        ),
        // Each keyframe says how to go on.
        (
            "at([25, 75], 100, [{opacity: 0, easing: 'steps(2)'}, {opacity: 0.5}, {opacity: 1}])",
            "0.25 0.75",
        ),
        ("at([50], 100, {opacity: [0, 1], easing: 'cubic-bezier(0, 1, 0, 1)'}) > 0.9", "true"),
        // Over what is there, and over another animation.
        (
            "way({transform: ['translateX(10px)', 'translateX(20px)'], composite: 'add'}, [50])",
            "15",
        ),
        (
            "(box.style.transform = 'translateX(100px)',
                way({transform: ['translateX(10px)', 'translateX(20px)']}, [50], {duration: 100, composite: 'add'}))",
            "115",
        ),
        ("way([{transform: 'translateX(0)'}], [50])", "50"),
        ("(box.style.transform = '', error(() => box.animate(null)))", "none"),
        (
            "(a => { a.pause(); const b = box.animate({opacity: [0.1, 0.1]}, {duration: 9, composite: 'add'});
                b.pause(); const sum = round(style('opacity')); a.cancel(); b.cancel(); return sum })(
                box.animate({opacity: [0.2, 0.2]}, 9))",
            "0.3",
        ),
        // Sizes that depend on others, variables, short names, and what is no value.
        (
            "(box.style.fontSize = '10px', box.style.setProperty('--far', '40px'), (a => {
                a.pause(); a.currentTime = 50; const before = style('width') + style('height');
                box.style.fontSize = '20px'; box.style.setProperty('--far', '80px');
                const after = style('width') + style('height'); a.cancel(); box.style.cssText = '';
                return before + ' ' + after })(box.animate({width: ['0', '2em'], height: ['0', 'var(--far)']}, 100)))",
            "10px20px 20px40px",
        ),
        (
            "(a => { a.pause(); const seen = style('marginLeft') + style('marginTop'); a.cancel(); return seen })(
                box.animate([{marginLeft: '3px', margin: '5px', nothing: 1, color: 'no color'}, {margin: '5px'}], 9))",
            "3px5px",
        ),
        (
            "(a => { a.pause(); a.currentTime = 60; const seen = style('visibility'); a.cancel(); return seen })(
                box.animate({visibility: ['visible', 'hidden'], easing: 'step-end'}, 100))",
            "visible",
        ),
        (
            "(a => { a.pause(); const seen = style('opacity') + getComputedStyle(pseudo, '::before').opacity;
                a.cancel(); return seen + getComputedStyle(pseudo, '::before').opacity })(
                pseudo.animate({opacity: [0.25, 1]}, {duration: 9, pseudoElement: '::before'}))",
            "10.250.5",
        ),
        // What the page says with `!important` stays.
        (
            "(box.style.setProperty('opacity', '0.7', 'important'), at([50], 100))",
            "0.7",
        ),
        ("box.style.cssText = ''", ""),
        // Libraries try such things to learn what the browser can do.
        ("error(() => box.animate({opacity: 0}, {easing: 'linear(0, 1)'}).cancel())", "none"),
        ("error(() => box.animate({opacity: 0}, {easing: 'odd'}))", "TypeError"),
        ("error(() => box.animate({opacity: 0}, {easing: 'ease odd'}))", "TypeError"),
        ("error(() => box.animate({opacity: [0, 1], easing: 'odd'}, 1))", "TypeError"),
        ("error(() => box.animate([{opacity: 0, easing: 'odd'}], 1))", "TypeError"),
        ("error(() => box.animate({opacity: 0}, -1))", "TypeError"),
        ("error(() => box.animate({opacity: 0}, {iterations: -1}))", "TypeError"),
        ("error(() => box.animate([{offset: 0.5}, {offset: 0.2}], 1))", "TypeError"),
        ("error(() => box.animate([{offset: 2}], 1))", "TypeError"),
        ("error(() => box.animate([1], 1))", "TypeError"),
        ("error(() => box.animate({}, {pseudoElement: 'before'}))", "SyntaxError"),
        ("document.getAnimations().length", "0"),
    ]);

    // It is also drawn.
    m.b.js("box.animate({transform: ['none', 'translateX(60px)']}, {duration: 100, fill: 'forwards'}); 0");
    m.b.wait("the box at its new place", |b| {
        b.see(|at| (at(20, 20), at(80, 20))) == ([255, 255, 255, 255], [255, 0, 0, 255])
    });
}

/// Duration, delay, curve, repetition, direction and what stays (patch 104, D-102).
fn animations_keep_to_their_times(dir: &Path) {
    let mut m = Mover::start(dir);
    m.says(&[
        // Without `fill`, the box is as before outside.
        ("at([-1, 0, 50, 99, 100], {duration: 100})", "1 0 0.5 0.99 1"),
        ("at([0, 49, 50, 100], {duration: 100, delay: 50})", "1 1 0 0.5"),
        ("at([0, 50], {duration: 100, delay: -50})", "0.5 1"),
        ("at([0], {duration: 100, delay: 50, fill: 'backwards'})", "0"),
        ("at([0, 200], {duration: 100, delay: 50, fill: 'both'}, {opacity: [0.2, 0.4]})", "0.2 0.4"),
        ("at([0, 200], {duration: 100, delay: 50, fill: 'forwards'}, {opacity: [0.2, 0.4]})", "1 0.4"),
        ("at([0, 200], {duration: 100, delay: 50, fill: 'none'}, {opacity: [0.2, 0.4]})", "1 1"),
        ("at([25, 75], {duration: 100, easing: 'steps(2)'})", "0 0.5"),
        ("at([50], {duration: 100, easing: 'ease-in'})", "0.315"),
        ("at([50, 150, 249, 250], {duration: 100, iterations: 2.5, fill: 'forwards'})", "0.5 0.5 0.49 0.5"),
        ("at([1e9 + 50], {duration: 100, iterations: Infinity})", "0.5"),
        ("at([0, 25], {duration: 100, iterationStart: 0.5})", "0.5 0.75"),
        ("at([25], {duration: 100, direction: 'reverse'})", "0.75"),
        ("at([25, 125, 225], {duration: 100, iterations: 3, direction: 'alternate'})", "0.25 0.75 0.25"),
        ("at([25, 125, 225], {duration: 100, iterations: 3, direction: 'alternate-reverse'})", "0.75 0.25 0.75"),
        ("at([0], {duration: 0, fill: 'forwards'}, {opacity: [0, 0.4]})", "0.4"),
        // The page can ask for all of it, and change it.
        (
            "(a => { a.pause(); a.currentTime = 150; const t = a.effect.getComputedTiming(); a.cancel();
                return [t.duration, t.activeDuration, t.endTime, t.localTime, round(t.progress), t.currentIteration, t.fill] })(
                box.animate({}, {duration: 100, iterations: 2, delay: 10, endDelay: 5}))",
            "100,200,215,150,0.4,1,none",
        ),
        ("JSON.stringify(new KeyframeEffect(null, null).getTiming())",
            r#"{"delay":0,"direction":"normal","duration":"auto","easing":"linear","endDelay":0,"fill":"auto","iterationStart":0,"iterations":1}"#),
        (
            "(a => { a.pause(); a.currentTime = 50; a.effect.updateTiming({duration: 200, direction: 'reverse'});
                const seen = round(style('opacity')); a.effect.setKeyframes({opacity: [0, 0.4]});
                const next = round(style('opacity')); a.effect.target = other;
                const moved = style('opacity') + round(style('opacity', other)); a.cancel();
                return [seen, next, moved] })(box.animate({opacity: [0, 1]}, 100))",
            "0.75,0.3,10.3",
        ),
    ]);
}

/// Play, pause, seek, reverse, cancel and finish, with their promises and events (patch 104, D-102).
fn animations_can_be_played(dir: &Path) {
    let mut m = Mover::start(dir);
    m.logs(&[
        (
            "const a = box.animate({opacity: [0, 1]}, {duration: 60, id: 'name'});
            log += [a.playState, a.pending, a.currentTime, a.startTime, a.playbackRate, a.id, a instanceof Animation];
            a.onfinish = e => log += ' event ' + [e.type, e.currentTime, e.timelineTime >= 60, e.target === a, e instanceof AnimationPlaybackEvent];
            log += ' ready ' + (await a.ready === a) + a.pending + (a.startTime > 0);
            log += ' finished ' + (await a.finished === a) + a.playState + a.currentTime + style('opacity');",
            "running,true,0,,1,name,true ready truefalsetrue finished truefinished601 event finish,60,true,true,true",
        ),
        // `await` is enough also if it is over already, and a second run has its own end.
        (
            "const a = box.animate({opacity: [0, 1]}, 20); await a.finished; await a.finished;
            const old = a.finished; a.play(); log += [a.playState, a.currentTime, a.finished === old]; await a.finished; log += ' again'",
            "running,0,false again",
        ),
        (
            "const a = box.animate({opacity: [0, 1]}, 40); await a.ready; a.pause();
            log += [a.playState, a.pending]; await a.ready; const time = a.currentTime;
            log += [a.pending, a.startTime, time < 40]; await new Promise(r => setTimeout(r, 80));
            log += [a.currentTime === time, a.playState]; a.play(); await a.finished; log += ' done'",
            "paused,truefalse,,truetrue,paused done",
        ),
        (
            "const a = box.animate({opacity: [0, 1]}, 1000); a.oncancel = e => log += ' event ' + [e.type, e.currentTime];
            a.addEventListener('finish', () => log += ' wrong'); a.finished.catch(e => log += ' ' + e.name);
            await a.ready; a.cancel(); log += [a.playState, a.currentTime, a.startTime, style('opacity')]; await 0",
            "idle,,,1 AbortError event cancel,",
        ),
        // Nobody listens to this promise, and that is no error.
        (
            "onunhandledrejection = () => log += 'wrong'; const a = box.animate({opacity: [0, 1]}, 1000); a.finished; a.ready;
            a.cancel(); await new Promise(r => setTimeout(r, 30)); onunhandledrejection = null",
            "",
        ),
        (
            "const a = box.animate({opacity: [0, 1]}, {duration: 1000, fill: 'forwards'}); a.onfinish = () => log += ' event';
            a.finish(); log += [a.playState, a.currentTime, style('opacity'), a.pending]; await a.finished; log += ' promise'",
            "finished,1000,1,false promise event",
        ),
        (
            "const a = box.animate({opacity: [0, 1]}, 50); await a.finished; a.reverse();
            log += [a.playbackRate, a.playState, a.currentTime]; await a.ready; log += ' ' + a.playbackRate; await a.finished; log += ' ' + a.currentTime",
            "1,running,50 -1 0",
        ),
        (
            "const a = box.animate({opacity: [0, 1]}, 1000); a.playbackRate = 20; await a.ready; const begin = performance.now();
            await a.finished; log += performance.now() - begin < 500; a.playbackRate = 1; a.updatePlaybackRate(2); log += a.playbackRate",
            "true2",
        ),
        (
            "const a = box.animate({opacity: [0, 1]}, 1000); await a.ready; a.updatePlaybackRate(3); log += a.playbackRate;
            await a.ready; log += a.playbackRate; a.startTime = document.timeline.currentTime - 100; log += Math.round(a.currentTime);
            a.currentTime = 999; log += a.playState; a.currentTime = 2000; log += a.playState",
            "13300runningfinished",
        ),
        // Libraries take the effect away to save memory, and make animations by hand.
        (
            "const a = box.animate({opacity: [0, 0]}, {duration: 10, fill: 'forwards'}); await a.finished; log += style('opacity');
            a.effect = null; log += style('opacity') + a.effect; const b = new Animation(new KeyframeEffect(box, {opacity: [0.5, 0.5]}, 30));
            log += b.playState + style('opacity'); b.play(); log += style('opacity'); await b.finished; log += b.playState",
            "01nullidle10.5finished",
        ),
        // Also where nothing is shown.
        (
            "await gone.animate({opacity: [0, 1]}, 30).finished; log += 'hidden'; const lone = document.createElement('p');
            await lone.animate({opacity: [0, 1]}, 30).finished; log += ' alone';
            const a = box.animate({opacity: [0, 0.5]}, 60); box.remove(); await a.finished; document.body.prepend(box); log += style('opacity')",
            "hidden alone1",
        ),
        // A drawing is a picture, so only the end is shown in it.
        (
            "drawing.innerHTML = '<svg><path id=line /></svg>'; const a = line.animate({opacity: [0, 0.5]}, {duration: 60, fill: 'forwards'});
            await a.ready; log += style('opacity', line); await a.finished; log += ' ' + style('opacity', line)",
            "1 0.5",
        ),
        // The end of an animation starts no transition, and its steps do not either.
        (
            "box.style.transition = 'opacity 0.2s'; style('opacity'); ontransitionrun = () => log += ' transition';
            const a = box.animate({opacity: [0, 0.5]}, 60); await a.finished; log += style('opacity');
            await new Promise(r => setTimeout(r, 50)); log += style('opacity');
            box.style.opacity = 0.9; style('opacity'); await new Promise(r => setTimeout(r, 50)); box.style.cssText = ''; ontransitionrun = null",
            "11 transition",
        ),
    ]);
    m.says(&[
        ("error(() => box.animate({}, {duration: 1, iterations: Infinity}).finish())", "InvalidStateError"),
        (
            "error(() => { const a = new Animation(new KeyframeEffect(box, {}, {duration: 1, iterations: Infinity})); a.playbackRate = -1; a.play() })",
            "InvalidStateError",
        ),
        ("error(() => { box.animate({}, 1).currentTime = null })", "TypeError"),
        ("box.animate({}, {duration: 1, timeline: null}).currentTime", "0"),
    ]);
}

/// `getAnimations`, `commitStyles`, and animations that others cover (patch 104, D-102).
fn animations_can_be_found_and_kept(dir: &Path) {
    let mut m = Mover::start(dir);
    m.b.js(
        "box.innerHTML = '<i></i>'; other.attachShadow({mode: 'open'}).innerHTML = '<b></b>';
        var ids = list => list.map(a => a.id).join();
        for (const [id, on] of [['box', box], ['inner', box.firstChild], ['shadow', other.shadowRoot.firstChild]])
            on.animate({opacity: [0, 1]}, {duration: 1e6, id});
        pseudo.animate({opacity: [0, 1]}, {duration: 1e6, id: 'pseudo', pseudoElement: '::before'}); 0",
    );
    m.says(&[
        ("ids(document.getAnimations())", "box,inner,pseudo"),
        ("ids(other.shadowRoot.getAnimations())", "shadow"),
        ("ids(box.getAnimations())", "box"),
        ("ids(box.getAnimations({subtree: true}))", "box,inner"),
        ("ids(pseudo.getAnimations())", ""),
        ("ids(pseudo.getAnimations({subtree: true}))", "pseudo"),
        ("ids(pseudo.getAnimations({pseudoElement: '::before'}))", "pseudo"),
        ("box.getAnimations()[0] === box.getAnimations()[0]", "true"),
        ("(box.getAnimations()[0].cancel(), ids(box.getAnimations()))", ""),
        ("(box.firstChild.getAnimations()[0].finish(), ids(document.getAnimations()))", "pseudo"),
        // Ends that stay are still there.
        (
            "(box.animate({opacity: 0.5}, {duration: 1, fill: 'forwards', id: 'stays'}).finish(), ids(box.getAnimations()))",
            "stays",
        ),
        ("box.getAnimations().forEach(a => a.cancel())", "undefined"),
    ]);
    m.logs(&[
        (
            "const a = box.animate({transform: 'translateX(9px)', opacity: [0, 0.25], marginTop: '2px'}, {duration: 10, fill: 'forwards'});
            await a.finished; a.commitStyles(); a.cancel(); log += box.getAttribute('style') + style('opacity'); box.style.cssText = ''",
            "opacity: 0.25; transform: translateX(9px); margin-top: 2px;0.25",
        ),
        (
            "const a = box.animate({opacity: [0, 1]}, 1000); a.pause(); a.currentTime = 400; a.commitStyles(); a.cancel();
            log += round(box.style.opacity); box.style.cssText = ''",
            "0.4",
        ),
        // The last of three stays. The others can still be written down.
        (
            "const all = [0.1, 0.2, 0.3].map(opacity => box.animate({opacity}, {duration: 10, fill: 'forwards'}));
            const kept = box.animate({opacity: 0.4}, {duration: 10, fill: 'forwards'}); kept.persist(); all.push(box.animate({opacity: 0.5}, {duration: 10, fill: 'forwards'}));
            all[0].onremove = e => log += e.type + ' '; await Promise.all(all.map(a => a.finished));
            await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
            log += all.map(a => a.replaceState) + kept.replaceState + box.getAnimations().length + style('opacity');
            all[0].commitStyles(); log += box.style.opacity + style('opacity'); box.style.cssText = ''",
            "remove removed,removed,removed,activepersisted20.50.10.5",
        ),
    ]);
    m.says(&[
        (
            "error(() => gone.animate({opacity: 0}, 1).commitStyles())",
            "InvalidStateError",
        ),
        (
            "error(() => pseudo.animate({opacity: 0}, {pseudoElement: '::before'}).commitStyles())",
            "NoModificationAllowedError",
        ),
    ]);
}

/// Nothing moves in a page that nobody sees, and it goes on afterwards (patch 104, D-102).
fn hidden_pages_do_not_animate(dir: &Path) {
    let mut m = Mover::start(dir);
    m.b.js("var steps = 0, moves = box.animate({opacity: [0, 1]}, {duration: 1000, iterations: Infinity}); 0");
    m.b.wait("it moves", |b| {
        b.js("String(moves.currentTime > 50)") == text("true")
    });
    m.b.tab.hide();
    let time = "String(moves.currentTime)";
    let mut times = Vec::new();
    for _ in 0..2 {
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_millis(500) {
            m.b.turn();
        }
        times.push(m.b.js(time));
    }
    assert_eq!(times[0], times[1]);
    m.b.tab.show();
    m.b.wait("it moves again", |b| {
        b.js("String(moves.currentTime > 600)") == text("true")
    });
    // One that stands still asks for no pictures, so the page rests.
    m.logs(&[(
        "const a = box.animate({opacity: [0, 1]}, 1e6); await a.ready; a.pause(); await a.ready; moves.cancel();
        await new Promise(r => setTimeout(r, 100)); const then = document.timeline.currentTime;
        await new Promise(r => setTimeout(r, 200)); log += document.timeline.currentTime === then",
        "true",
    )]);
}

/// An endless animation cost power and memory for ever after its element had left the page (D-103).
fn animations_rest_without_a_page(dir: &Path) {
    let mut m = Mover::start(dir);
    // The time of the page stands still when nothing asks for pictures.
    m.b.js("var on = document.createElement('div'), all;
        const endless = {duration: 1000, iterations: Infinity};
        const wait = ms => new Promise(r => setTimeout(r, ms));
        const rests = async () => { await wait(150); const then = document.timeline.currentTime;
            await wait(200); log += document.timeline.currentTime === then ? 'rests ' : 'moves ' };
        const number = () => document.getAnimations().length; 0");
    m.logs(&[
        (
            "document.body.append(on);
            all = Array.from({length: 20}, () => on.animate({opacity: [0, 1]}, endless));
            await all[0].ready; await rests(); on.remove(); await rests(); log += number()",
            "moves rests 0",
        ),
        // It goes on where it would be by now, and can be used in between.
        (
            "document.body.append(on); await rests(); log += number() + all[3].playState;
            log += all[3].currentTime > 600; on.remove(); await rests(); all[3].cancel(); all[4].pause();
            await rests(); document.body.append(on); await all[5].ready; log += number() + all[4].playState;
            for (const a of all) a.cancel(); on.remove()",
            "moves 20runningtruerests rests 19paused",
        ),
        // Moving an element to another place is no end, and what ends by itself still says so.
        (
            "document.body.append(on); const a = on.animate({opacity: [0, 1]}, endless); await a.ready;
            document.body.prepend(on); await rests(); log += a.playState + number(); a.cancel();
            const b = on.animate({opacity: [0, 1]}, {duration: 120, fill: 'forwards'}); on.remove();
            await b.finished; log += b.playState; await rests(); log += number()",
            "moves running1finishedrests 0",
        ),
    ]);
}

/// Pages hear whether the user wants less motion, at once and not in Research (patch 105, D-102).
fn pages_hear_of_less_motion(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>ready</title><style>@media (prefers-reduced-motion) { html { color: red } }</style>
            <script>var heard = '', query = matchMedia('(prefers-reduced-motion: reduce)');
            query.onchange = e => heard += e.matches</script>",
        )
    });
    let mut b = Browser::start_set("standard", dir, |s| s.motion = Motion::Off);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    let says = "query.matches + getComputedStyle(document.documentElement).color + heard";
    assert_eq!(b.js(says), text("truergb(255, 0, 0)"));
    for (motion, expected) in [
        (Motion::On, "falsergb(0, 0, 0)false"),
        (Motion::Off, "truergb(255, 0, 0)falsetrue"),
    ] {
        let mut settings = b.engine.with_profile(|p| p.settings.clone());
        settings.motion = motion;
        b.engine.set_settings(settings).unwrap();
        b.wait("the page to hear it", |b| b.js(says) == text(expected));
    }
}

/// Scripts ask an inline element where it is, also if there is a block in it. They got the size 0, as
/// with the sign beside the names of channels on YouTube (patch 101, D-100).
fn inline_elements_are_as_large_as_their_blocks(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>ready</title><style>body { margin: 0; font: 16px/20px Consolas }
            div { width: 100px; height: 30px }</style>
            <span class=x><div></div></span>
            <span class=x><b><div></div></b></span>
            <span class=x><div></div><div style='margin: 10px 0 0 50px'></div></span>
            <span class=x><div style='position: absolute'></div></span>
            <span class=x><div style='float: left'></div></span>
            <p style='clear: both; margin: 0'><span class=x>four</span></p>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    let sizes = "[...document.querySelectorAll('.x')].map(e => e.getBoundingClientRect())
        .map(r => Math.round(r.width) + 'x' + Math.round(r.height)).join()";
    let first = b.js(sizes);
    let JSValue::String(first) = first else {
        panic!("{first:?}")
    };
    let (blocks, others) = first.split_at(first.match_indices(',').nth(2).unwrap().0);
    assert_eq!(blocks, "100x30,100x30,150x70");
    // What lies outside of the lines does not count, and plain text is as before.
    assert!(
        others.starts_with(",0x") && others.contains(",35x"),
        "{others}"
    );
    let rects = "[...document.querySelector('.x').getClientRects()].filter(r => r.width).map(r => r.width + 'x' + r.height).join()";
    assert_eq!(b.js(rects), text("100x30"));
}

/// While the sidebar opens, a page is laid out for the width that it will have, and only once. Its
/// right side jumped at the end of the way (patch 100, D-100).
fn pages_get_their_next_width_early(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>ready</title><style>html { background: #f00 }
            p { position: fixed; top: 0; right: 0; width: 40px; height: 40px; margin: 0; background: #00f }
            </style><p></p><script>var times = 0; onresize = () => times++</script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    let state = "innerWidth + ' ' + times";
    assert_eq!(b.js(state), text("800 0"));
    let whole = winit::dpi::PhysicalSize::new(800, 600);
    paint::lay_out_for(Some(500));
    b.tab.resize(whole);
    b.wait("the next width", |b| b.js(state) == text("500 1"));
    // The box at the right side is there, and beside the page lies its color.
    let colors = |b: &mut Browser| b.see(|at| [at(480, 20), at(650, 20), at(780, 20)].map(color));
    b.wait("the next picture", |b| colors(b) == ["blue", "red", "red"]);
    // The same again changes nothing, and the end of the way neither.
    paint::lay_out_for(Some(500));
    b.tab.resize(whole);
    b.tab.resize(winit::dpi::PhysicalSize::new(500, 600));
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(400) {
        b.turn();
    }
    assert_eq!(b.js(state), text("500 1"));
    // The way back: wide at once.
    b.tab.resize(whole);
    b.wait("the whole width", |b| b.js(state) == text("800 2"));
    b.wait("the whole picture", |b| colors(b) == ["red", "red", "blue"]);
}

/// Beside a dark page there was a white area until the page had been laid out anew (patch 83,
/// D-084).
fn a_page_that_grows_keeps_its_color(dir: &Path) {
    let server = Server::start(|path| {
        let style = match path {
            "/red" => "html { background: #f00 }",
            "/part" => "div { background: #f00; height: 300px }",
            _ => "",
        };
        page(
            "",
            &format!("<title>ready</title><style>{style}</style><body><div>Words</div>"),
        )
    });
    let mut b = Browser::start("standard", dir);
    for (path, expected) in [
        ("/red", [255, 0, 0, 255]),
        ("/part", [255; 4]),
        ("/plain", [255; 4]),
        ("/red", [255, 0, 0, 255]),
    ] {
        b.engine.navigate(&b.tab, server.url("plain.test", path));
        b.wait(path, |b| {
            let url = b.tab.url();
            url.is_some_and(|u| u.path() == path) && b.tab.load_status() == LoadStatus::Complete
        });
        b.wait_title("ready");
        b.see(|_| ());
        b.js("setTimeout(() => {
                document.title = 'busy';
                const end = performance.now() + 3000;
                while (performance.now() < end);
                document.title = 'done';
            }, 0); 0");
        b.wait_title("busy");
        b.tab.resize(winit::dpi::PhysicalSize::new(1000, 700));
        let all = DeviceIntRect::from_size(DeviceIntSize::new(1000, 700));
        let mut seen = [0; 4];
        b.wait("a larger picture", |b| {
            seen = b.context.read_to_image(all).unwrap().get_pixel(980, 680).0;
            seen[..3] != [0; 3]
        });
        // The page has had no time for it.
        assert_eq!(b.tab.page_title().as_deref(), Some("busy"));
        assert_eq!(seen, expected, "{path}");
        b.wait_title("done");
        b.tab.resize(winit::dpi::PhysicalSize::new(800, 600));
    }
}

/// The styles of what is not shown are kept until something changes (patch 50, D-069). Edge gives
/// the same answers.
fn styles_of_hidden_boxes_follow_every_change(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style id=rules>
            #hidden { color: rgb(1, 1, 1) } .c { color: rgb(2, 2, 2) } .up .leaf { margin-left: 3px }
            i + .leaf { padding-top: 4px } input:checked ~ .leaf { top: 5px } .leaf:empty { right: 6px }
            #wrap { display: contents }</style>
            <div id=outer><div id=hidden style='display: none'>
                <div id=near><input type=checkbox id=check><b></b><span class=leaf id=leaf>a</span></div>
                <div style='display: flex'><div id=wrap><span id=word>a</span></div></div>
            </div></div><script>
            const style = getComputedStyle(leaf), rules = document.styleSheets[0];
            // Asked twice, so that the second answer comes from memory.
            const ask = () => {
                const once = () => [style.color, style.marginLeft, style.paddingTop, style.top, style.right,
                    style.getPropertyValue('--v'), getComputedStyle(word).display].join(' ');
                const first = once();
                return first === once() ? first : 'two answers';
            };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    for (change, expected) in [
        ("0", "rgb(1, 1, 1) 0px 0px auto auto  block"),
        (
            "near.className = 'c'",
            "rgb(2, 2, 2) 0px 0px auto auto  block",
        ),
        (
            "near.className = ''",
            "rgb(1, 1, 1) 0px 0px auto auto  block",
        ),
        (
            "outer.className = 'up'",
            "rgb(1, 1, 1) 3px 0px auto auto  block",
        ),
        (
            "leaf.before(document.createElement('i'))",
            "rgb(1, 1, 1) 3px 4px auto auto  block",
        ),
        (
            "leaf.previousSibling.remove()",
            "rgb(1, 1, 1) 3px 0px auto auto  block",
        ),
        (
            "check.checked = true",
            "rgb(1, 1, 1) 3px 0px 5px auto  block",
        ),
        (
            "check.checked = false",
            "rgb(1, 1, 1) 3px 0px auto auto  block",
        ),
        (
            "leaf.textContent = ''",
            "rgb(1, 1, 1) 3px 0px auto 6px  block",
        ),
        ("leaf.append('b')", "rgb(1, 1, 1) 3px 0px auto auto  block"),
        (
            "leaf.style.color = 'rgb(9, 9, 9)'",
            "rgb(9, 9, 9) 3px 0px auto auto  block",
        ),
        (
            "leaf.style.color = ''",
            "rgb(1, 1, 1) 3px 0px auto auto  block",
        ),
        (
            "document.documentElement.style.setProperty('--v', 'y')",
            "rgb(1, 1, 1) 3px 0px auto auto y block",
        ),
        (
            "rules.insertRule('.leaf { color: rgb(7, 7, 7) }', 0)",
            "rgb(7, 7, 7) 3px 0px auto auto y block",
        ),
        (
            "rules.cssRules[0].style.color = 'rgb(8, 8, 8)'",
            "rgb(8, 8, 8) 3px 0px auto auto y block",
        ),
        (
            "rules.deleteRule(0)",
            "rgb(1, 1, 1) 3px 0px auto auto y block",
        ),
        (
            "outer.append(near)",
            "rgb(0, 0, 0) 3px 0px auto auto y block",
        ),
        (
            "hidden.prepend(near)",
            "rgb(1, 1, 1) 3px 0px auto auto y block",
        ),
    ] {
        assert_eq!(
            b.js(&format!("ask(); {change}; ask()")),
            text(expected),
            "{change}"
        );
    }
}

/// `@container`: 12 of 27 sites style a box by the size of a box around it (patches 44 to 46,
/// D-068). Edge puts every one of these boxes where it is expected here.
fn styles_can_ask_how_big_a_box_is(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0; font: 16px/24px Consolas }
            #place { position: relative; width: 400px }
            i { display: block; height: 10px }
            </style><div id=place></div><script>
            const wide = '@container (min-width: 300px) { .k { width: 100px } }';
            // Where the boxes with the class x are, at first and after each step.
            const lie = (css, html, ...steps) => {
                place.innerHTML = `<style>${css}</style>${html}`;
                const look = () => [...place.querySelectorAll('.x')].map(e => {
                    const r = e.getBoundingClientRect();
                    return [r.x, r.y, r.width, r.height].map(Math.round).join(' ');
                }).join(' | ');
                return [look(), ...steps.map(step => (step(place.children[1].style), look()))].join(' ; ');
            };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    for (name, ask, expected) in [
        (
            "a size that changes, and the box around the container",
            "lie(wide, `<div style='container-type: inline-size; padding: 0 5px'><i class='k x'></i></div>`,
                s => s.width = '200px', s => s.width = '310px', s => place.style.width = '305px',
                s => s.width = '', s => place.style.width = '')",
            "5 0 100 10 ; 5 0 200 10 ; 5 0 100 10 ; 5 0 100 10 ; 5 0 295 10 ; 5 0 100 10",
        ),
        (
            "containers in containers, with names",
            "lie(`@container one (width > 300px) { .k { width: 30px } }
                @container two (width > 100px) { .k { height: 33px } }
                @container (width > 300px) { .k { margin: 9px } }
                @container (width > 1px) or (banana) { .k { margin: 9px } }`,
                `<div style='container: one / inline-size'><div style='container: two / inline-size; width: 150px'>
                    <i class='k x'></i></div></div>`, s => s.width = '200px', s => s.width = '')",
            "0 0 30 33 ; 0 0 150 33 ; 0 0 30 33",
        ),
        (
            "each container changes the one in it",
            "lie(`.o { container-type: inline-size; height: 4px }
                @container (width > 300px) { .o { width: 250px } }
                @container (200px < width < 300px) { .o { width: 150px } }
                @container (100px < width < 200px) { .o { width: 50px } }`,
                `<div class='o x'><div class='o x'><div class='o x'><div class='o x'></div></div></div></div>`,
                s => s.width = '270px')",
            "0 0 400 4 | 0 0 250 4 | 0 0 150 4 | 0 0 50 4 ; 0 0 270 4 | 0 0 150 4 | 0 0 50 4 | 0 0 50 4",
        ),
        (
            "in a row, and in a grid",
            "lie(wide, `<div><div style='container-type: inline-size; flex: 1'><i class='k x'></i></div>
                <i class=x style='width: 60px'></i></div>`, s => s.display = 'flex', s => s.width = '350px',
                s => s.cssText = 'display: grid; grid-template-columns: 3fr 1fr',
                s => s.gridTemplateColumns = '1fr 1fr')",
            "0 0 100 10 | 0 10 60 10 ; 0 0 100 10 | 340 0 60 10 ; 0 0 290 10 | 290 0 60 10 ; \
             0 0 100 10 | 300 0 60 10 ; 0 0 200 10 | 200 0 60 10",
        ),
        (
            "a name that comes later",
            "lie(`@container a (width > 1px) { .k { width: 13px } }`,
                `<div style='container-type: inline-size'><i class='k x'></i></div>`,
                s => s.containerName = 'b a', s => s.containerName = 'b')",
            "0 0 400 10 ; 0 0 13 10 ; 0 0 400 10",
        ),
        (
            "heights and units",
            "lie(`@container (height > 50px) and (orientation: landscape) { .k { width: 10cqw } }
                .k { height: 50cqh } .m { width: 10cqmin; height: 10cqmax }`,
                `<div style='container-type: size; height: 60px'><i class='k x'></i><i class='m x'></i></div>`,
                s => s.height = '40px', s => s.height = '')",
            "0 0 40 30 | 0 30 6 40 ; 0 0 400 20 | 0 20 4 40 ; 0 0 400 0 | 0 0 0 40",
        ),
        (
            "a container that starts and stops to be one",
            "lie(wide, `<div class=x><i class='k x'></i></div>`,
                s => s.containerType = 'inline-size', s => s.containerType = '', s => s.containerType = 'size',
                s => s.containerType = 'inline-size', s => s.display = 'contents', s => s.display = 'grid',
                s => s.containerType = 'normal')",
            "0 0 400 10 | 0 0 400 10 ; 0 0 400 10 | 0 0 100 10 ; 0 0 400 10 | 0 0 400 10 ; \
             0 0 400 0 | 0 0 100 10 ; 0 0 400 10 | 0 0 100 10 ; 0 0 0 0 | 0 0 400 10 ; \
             0 0 400 10 | 0 0 100 10 ; 0 0 400 10 | 0 0 400 10",
        ),
        (
            "what is in a container does not make it wider",
            "lie('', `<div style='display: flex'>
                <div class=x style='container-type: inline-size'><i style='width: 50px'></i></div>
                <div class=x style='container-type: inline-size; flex: 1'></div><i class=x style='width: 60px'></i>
                </div><b class=x style='container-type: inline-size; float: left'>a</b>`)",
            "0 0 0 10 | 0 0 340 10 | 340 0 60 10 | 0 10 0 24",
        ),
        (
            "and does not move what is around it",
            "lie('', `<div class=x style='container-type: inline-size'><i class=x style='margin: 20px 0'></i>
                <i class=x style='float: left; width: 30px; height: 50px'></i></div><i class=x></i>`)",
            "0 0 400 100 | 0 20 400 10 | 0 50 30 50 | 0 100 400 10",
        ),
        (
            "columns",
            "lie('@container (inline-size > 80px) { .k { inline-size: 13px } }',
                `<div style='container-type: inline-size; writing-mode: vertical-lr; height: 90px'><i class='k x'></i></div>`,
                s => s.height = '70px')",
            "0 0 0 13 ; 0 0 0 10",
        ),
        (
            "made up boxes",
            "lie(`.k::before { content: \"\"; display: block; height: 10cqw }`,
                `<div class='k x' style='container-type: inline-size'></div>`, s => s.width = '100px')",
            "0 0 400 40 ; 0 0 100 10",
        ),
    ] {
        assert_eq!(b.js(ask), text(expected), "{name}");
    }
    // Nothing moves from the place that it had before its container was measured.
    assert_eq!(
        b.js(
            "lie(`.k { width: 10px; transition: width 9s linear } ${wide}`,
            `<div style='container-type: inline-size'><i class='k x'></i></div>`)"
        ),
        text("0 0 100 10")
    );
    // Two containers that change each other forever do not stop the page.
    b.js("lie(`@container (width > 200px) { .a { width: 250px } } @container (width <= 200px) { .a { width: 10px } }`,
        `<div style='display: flex'><div style='container-type: inline-size; flex: 1'><i class=a></i></div>
            <div style='container-type: inline-size; flex: 1'><i class='a x'></i></div></div>`)");
    // Scripts can read the rules. That stopped the page before.
    let rules = "place.innerHTML = `<style>@container one (width > 300px) { i { width: 1px } }</style>`;
        var r = place.firstChild.sheet.cssRules[0];
        [r.constructor.name, r.containerName, r.containerQuery, r.conditionText, r.cssRules.length].join(';')";
    assert_eq!(
        b.js(rules),
        text("CSSContainerRule;one;(width > 300px);one (width > 300px);1")
    );
    assert_eq!(
        b.js("['(container-type: size)', '(container: a / inline-size)', '(width: 1cqi)'].map(s => CSS.supports(s)).join(' ')"),
        text("true true true")
    );
}

/// `:has()`: 17 of 27 sites style a box by what is in it or beside it (patch 34, D-064).
fn styles_can_ask_what_is_inside(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            .t { color: rgb(0, 0, 0) }
            #in_:has(.x), #child:has(> b), #none:not(:has(i)), #next:has(+ .y), #later:has(~ .y),
            #check:has(:checked), #attribute:has([data-open]), #empty:has(u:empty),
            #first:has(> i:first-child) { color: rgb(1, 1, 1) }
            #below:has(.x) .c { color: rgb(2, 2, 2) }
            #before:has(.x) + .t { color: rgb(3, 3, 3) }
            body:has(.dark) #theme { color: rgb(4, 4, 4) }
            </style>
            <div class=t id=in_><p><i></i></p></div><div class=t id=child><p><b></b></p></div>
            <div class=t id=none><p></p></div><div class=t id=next></div><p></p>
            <div class=t id=later></div><p></p><p></p>
            <div class=t id=check><input type=checkbox></div><div class=t id=attribute><p></p></div>
            <div class=t id=empty><u>a</u></div><div class=t id=first><b></b><i></i></div>
            <div id=below><p></p><i class='t c'></i></div>
            <div id=before><p></p></div><div class=t id=after></div><div class=t id=theme></div>
            <script>
            const $ = q => document.querySelector(q);
            const add = (where, tag, name = '') => {
                const e = document.createElement(tag); e.className = name; $(where).append(e);
            };
            const color = q => getComputedStyle($(q)).color.match(/\\d+/)[0];
            const cases = {
                in_: ['#in_', () => add('#in_ i', 'u', 'a x'), () => $('#in_ .x').remove()],
                child: ['#child', () => add('#child', 'b'), () => $('#child > b').remove()],
                none: ['#none', () => add('#none p', 'i'), () => $('#none i').remove()],
                next: ['#next', () => $('#next + p').className = 'y', () => $('#next + p').className = ''],
                later: ['#later', () => $('#later + p + p').className = 'y', () => $('#later + p + p').remove()],
                check: ['#check', () => $('#check input').click(), () => $('#check input').checked = false],
                attribute: ['#attribute', () => $('#attribute p').dataset.open = '', () => delete $('#attribute p').dataset.open],
                empty: ['#empty', () => $('#empty u').textContent = '', () => $('#empty u').append('b')],
                first: ['#first', () => $('#first b').remove(), () => $('#first').prepend(document.createElement('b'))],
                below: ['#below .c', () => add('#below p', 'b', 'x'), () => $('#below .x').remove()],
                before: ['#after', () => add('#before p', 'b', 'x'), () => $('#before .x').remove()],
                theme: ['#theme', () => add('body', 'b', 'dark'), () => $('b.dark').remove()],
            };
            const colors = () => Object.values(cases).map(c => color(c[0])).join('');
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let (off, on) = ("001000000000", "110111111234");
    assert_eq!(b.js("colors()"), text(off));
    // In between, the page is drawn, so that every change begins with finished styles.
    for (step, expected) in [(1, on), (2, off)] {
        b.js(&format!(
            "Object.values(cases).forEach(c => c[{step}]()); 0"
        ));
        b.pixel();
        assert_eq!(b.js("colors()"), text(expected), "step {step}");
    }
    // One after the other, asked for at once.
    b.js("later.after(document.createElement('p'), document.createElement('p')); 0");
    assert_eq!(
        b.js("Object.values(cases).map(c => { c[1](); return color(c[0]) }).join('')"),
        text(on)
    );
    assert_eq!(
        b.js("`${CSS.supports('selector(:has(a))')} ${document.querySelectorAll('div:has(> .x, > .c)').length} ${in_.matches(':has(.x)')}`"),
        text("true 1 true")
    );
}

/// Letters that are cut out of a picture or of colors, as on Instagram (patch 37, D-064).
fn letters_can_have_a_background(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0; font: 20px/40px Consolas }
            #place { width: 110px }
            .cut { background: linear-gradient(90deg, red 50%, blue 50%); background-clip: text;
                color: transparent }
            div, span, p { margin: 0 }
            </style><div id=place></div><script>
            // Every letter is a full block, 11 pixels wide.
            const word = '\\u2588'.repeat(10);
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // In the left and the right half of the letters, and above them.
    let colors = |b: &mut Browser| -> [&'static str; 3] {
        b.see(|at| {
            [(25, 20), (85, 20), (25, 3)].map(|(x, y)| match at(x, y) {
                [255, 255, 255, _] => "white",
                [_, 128, _, _] => "green",
                pixel => color(pixel),
            })
        })
    };
    for (name, html, expected) in [
        (
            "block",
            "<p class=cut>${word}</p>",
            ["red", "blue", "white"],
        ),
        (
            "in a line",
            "<span class=cut>${word}</span>",
            ["red", "blue", "white"],
        ),
        (
            "inside",
            "<p class=cut><b>${word}</b></p>",
            ["red", "blue", "white"],
        ),
        (
            "one color",
            "<p class=cut style='background: rgb(0 128 0); background-clip: text'>${word}</p>",
            ["green", "green", "white"],
        ),
        (
            "older name",
            "<p class=cut style='-webkit-background-clip: text; -webkit-text-fill-color: transparent; color: #0f0'>${word}</p>",
            ["red", "blue", "white"],
        ),
        // The letters are still drawn over it, and without the property it is a bar.
        (
            "with a color",
            "<p class=cut style='color: rgb(0 128 0)'>${word}</p>",
            ["green", "green", "white"],
        ),
        (
            "without",
            "<p class=cut style='background-clip: border-box'>${word}</p>",
            ["red", "blue", "red"],
        ),
        (
            "no letters",
            "<p class=cut>&nbsp;</p>",
            ["white", "white", "white"],
        ),
    ] {
        b.js(&format!("place.innerHTML = `{html}`; 0"));
        assert_eq!(colors(&mut b), expected, "{name}");
    }
}

/// `requestIdleCallback` (patch 68, D-075): in order, with an end that is near, and never twice.
fn pages_can_work_later(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><script>
            const log = [];
            const some = d => d.timeRemaining() > 0 && d.timeRemaining() <= 50;
            requestIdleCallback(d => {
                log.push('first', d instanceof IdleDeadline && some(d) && !d.didTimeout);
                requestIdleCallback(() => {
                    log.push('asked meanwhile');
                    let n = 0;
                    const again = () => {
                        n += 1;
                        if (n < 5) requestIdleCallback(again);
                        else document.title = log.join(' ');
                    };
                    again();
                });
                // Takes all of its time, so that only what cannot wait comes in the same turn.
                while (d.timeRemaining() > 0);
            });
            const gone = requestIdleCallback(() => log.push('cancelled'));
            requestIdleCallback(() => { log.push('second'); throw 'a mistake'; });
            requestIdleCallback(d => log.push('cannot wait', d.didTimeout), { timeout: 1 });
            cancelIdleCallback(gone);
            cancelIdleCallback(12345);
            log.push('now');
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("now first true cannot wait true second asked meanwhile");
}

/// How long all threads of this process have worked, without its page processes.
fn worked() -> Duration {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut times = [FILETIME::default(); 4];
    let [start, end, kernel, user] = &mut times;
    // SAFETY: All four live until it returns.
    unsafe { GetProcessTimes(GetCurrentProcess(), start, end, kernel, user) }.unwrap();
    let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) + u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

/// While a script holds up a page, the engine looks for what comes next and fetches it. It must not
/// take the file that the page will not show (patch 76).
fn pictures_are_fetched_once(dir: &Path) {
    let server = Server::start(|path| {
        if path == "/slow.js" {
            thread::sleep(Duration::from_secs(1));
            return page("", "document.title = 'waited'");
        }
        page(
            "",
            "<title>start</title><script src=/slow.js></script><img src=/plain>
            <img src=/no1 srcset='/yes1 1x'>
            <picture><source srcset=/yes2><img src=/no2></picture><img src=/after>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("top.test", "/"));
    b.wait_title("waited");
    b.settle();
    let seen = server.seen.lock().unwrap().clone();
    let asked = |path: &str| {
        let line = format!("GET {path} ");
        seen.iter().filter(|r| r.starts_with(&line)).count()
    };
    let all = ["/plain", "/yes1", "/yes2", "/after", "/no1", "/no2"].map(asked);
    assert!(all[..4].iter().all(|n| *n > 0), "{all:?}");
    assert_eq!(all[4..], [0, 0]);
    b.close();
}

/// While the next page is on its way, a frame of the page before loads. That must not make Aegis
/// judge the first requests of the next page by the rules of the page before.
fn next_page_has_its_own_rules(dir: &Path) {
    let (go, held) = channel::<()>();
    let held = Mutex::new(held);
    let port = Arc::new(Mutex::new(0));
    let own = port.clone();
    let server = Server::start(move |path| {
        let port = *own.lock().unwrap();
        if path == "/next" {
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(20));
        }
        match path {
            "/next" | "/last" => page(
                "",
                &format!(
                    "<title>{path}</title><link rel=stylesheet
                    href='http://static.hotjar.com:{port}{path}-style'>"
                ),
            ),
            _ => page(
                "",
                &format!(
                    "<title>before</title><iframe id=frame></iframe>
                    <a id=link href='http://allowed.test:{port}/next'>www.other.example</a>"
                ),
            ),
        }
    });
    *port.lock().unwrap() = server.port;
    let mut b = Browser::start("standard", dir);
    let mut settings = b.engine.with_profile(|p| p.settings.clone());
    settings.ads_allowed = vec!["allowed.test".into()];
    b.engine.set_settings(settings).unwrap();
    b.engine.navigate(&b.tab, server.url("before.test", "/"));
    b.wait_title("before");
    b.settle();
    b.js("link.click(); 0");
    let (warning, _) = b.warning();
    assert!(b.engine.proceed(&warning));
    b.wait("the next page", |_| server.asked_for("/next").is_some());
    for path in ["/one", "/two"] {
        b.js(&format!("frame.src = '{path}'; 0"));
        b.wait("the frame", |b| {
            b.js("String(frame.contentDocument?.title)") == text("before")
                && server.asked_for(path).is_some()
        });
    }
    b.settle();
    go.send(()).unwrap();
    b.wait("the allowed part", |_| {
        server.asked_for("/next-style").is_some()
    });
    // And what Link Guard noted about the link is still there.
    b.wait_title("/next");
    let rules: Vec<_> = b.engine.signs(&b.tab).iter().map(|s| s.rule).collect();
    assert!(rules.contains(&"link.text-differs"), "{rules:?}");
    // And the other way round.
    b.engine
        .navigate(&b.tab, server.url("before.test", "/last"));
    b.wait_title("/last");
    b.settle();
    assert_eq!(server.asked_for("/last-style"), None);
    assert_eq!(b.engine.blocked(&b.tab)["static.hotjar.com"], 1);
    b.close();
}

/// Searches find elements that share an id, in the order of the page, however it was changed. And a
/// search that has nothing to do with ids is not slower where many share one (patch 79).
fn same_ids_are_found(dir: &Path) {
    let mut b = Browser::start("standard", dir);
    let server = Server::start(|_| page("", "<title>ids</title><main></main>"));
    b.engine.navigate(&b.tab, server.url("ids.test", "/"));
    b.wait_title("ids");
    let found = b.js("(() => {
            const main = document.querySelector('main');
            const row = (id) => {
                const p = document.createElement('p');
                p.id = id;
                p.innerHTML = '<b class=in></b>';
                return p;
            };
            const all = (root) => [...root.getElementsByTagName('*')];
            const wrong = [];
            const check = (step) => {
                for (const root of [document, main, main.lastElementChild ?? main]) {
                    const same = (search, right) => {
                        const got = [...root.querySelectorAll(search)];
                        const first = root.querySelector(search);
                        if (got.length !== right.length || got.some((e, i) => e !== right[i])
                            || first !== (right[0] ?? null)) wrong.push(step + ' ' + search);
                    };
                    const ids = all(root).filter((e) => e.id === 'a');
                    same('#a', ids);
                    same('p#a', ids);
                    same('#a, #b', all(root).filter((e) => e.id === 'a' || e.id === 'b'));
                    same('#a > .in', all(root).filter((e) => e.parentNode.id === 'a' && e.className));
                    same('#none', []);
                }
                const first = all(document).find((e) => e.id === 'a') ?? null;
                if (document.getElementById('a') !== first) wrong.push(step + ' by id');
            };
            check('empty');
            main.append(row('a'));
            check('one');
            main.append(row('b'), row('a'), row('a'));
            check('three');
            main.prepend(row('a'));
            check('one before');
            main.lastElementChild.append(row('a'), row('b'));
            check('one inside');
            main.append(main.firstElementChild);
            check('moved');
            main.firstElementChild.remove();
            main.children[1].id = 'c';
            check('fewer');
            while (main.firstChild) main.firstChild.remove();
            check('none');
            return wrong.join('; ') || 'right';
        })()");
    assert_eq!(found, text("right"));
    let times = b.js("(() => {
            const main = document.querySelector('main');
            for (let i = 0; i < 20000; i++) main.append(document.createElement('i'));
            const small = document.createElement('div');
            main.append(small);
            const time = (id) => {
                const start = performance.now();
                for (let i = 0; i < 300; i++) {
                    const e = document.createElement('u');
                    if (id) e.id = id;
                    small.append(e);
                    small.querySelectorAll('b');
                }
                small.replaceChildren();
                return performance.now() - start;
            };
            time('');
            const without = time('');
            const same = time('same');
            return same < without * 5 + 30 ? 'quick' : `${without} ms, with ids ${same} ms`;
        })()");
    assert_eq!(times, text("quick"));
    b.close();
}

/// A page is told which elements can be seen, also inside boxes that clip or scroll, and anew after
/// each of them has moved (patch 80).
fn visible_parts_are_noticed(dir: &Path) {
    let mut b = Browser::start("standard", dir);
    let server = Server::start(|_| {
        page(
            "",
            "<title>start</title><style>
            body { margin: 0 } i { display: block; height: 50px }
            .box { height: 100px; width: 200px; position: relative }
            #scrolls { overflow: auto } #clips { overflow: hidden }
            #far { margin-top: 3000px }</style>
            <div class=box id=scrolls><div><i></i><i></i><i></i><i></i></div></div>
            <div class=box id=clips><div><i></i><i></i><i></i><i></i></div></div>
            <div class=box id=open><div><i></i><i></i><i></i></div></div>
            <div id=far><i></i></div><script>
            const seen = new Map();
            const note = (list) => {
                for (const one of list) seen.set(one.target, one.isIntersecting);
            };
            const all = [...document.querySelectorAll('i')];
            // Two watchers, so that the second one meets what the first has asked about.
            const second = new IntersectionObserver(() => {}, { threshold: 0.5 });
            const first = new IntersectionObserver(note, { threshold: 0.5 });
            for (const one of all) { second.observe(one); first.observe(one); }
            const state = () => all.map((one) => seen.get(one) ? 1 : 0).join('');
            </script>",
        )
    });
    b.engine.navigate(&b.tab, server.url("seen.test", "/"));
    b.wait_title("start");
    for (step, right) in [
        ("0", "110011001110"),
        ("scrolls.scrollTop = 100", "001111001110"),
        ("clips.scrollTop = 50", "001101101110"),
        (
            "clips.style.overflow = 'visible'; clips.scrollTop",
            "001111111110",
        ),
        (
            "scrolls.style.height = '200px'; scrolls.scrollTop",
            "111111111110",
        ),
        ("scrollTo(0, document.body.scrollHeight)", "000000000001"),
    ] {
        b.js(step);
        let mut last = text("");
        b.wait(step, |b| {
            last = b.js("state()");
            last == text(right)
        });
    }
    b.close();
}

/// What lies in boxes with a place of their own lies in the right order: by `z-index`, and else by
/// its place in the page, however deep it is (patch 81).
fn layers_lie_in_order(dir: &Path) {
    let mut b = Browser::start("standard", dir);
    let server = Server::start(|_| {
        page(
            "",
            "<title>layers</title><style>
            body { margin: 0 } div, b { position: relative }
            section { position: absolute; top: 0; width: 100px; height: 100px }
            b { position: absolute; left: 0; top: 0; width: 100px; height: 100px }
            .r { background: red } .g { background: lime } .u { background: blue }</style>
            <section style='left: 0'>
              <div><div><div><b class=g style='z-index: 2'></b></div></div></div>
              <div><div><b class=r style='z-index: 1'></b></div></div><b class=r></b></section>
            <section style='left: 100px'>
              <div><div><b class=r></b><div><b class=r></b></div></div></div>
              <div><div><b class=u></b></div></div></section>
            <section style='left: 200px; z-index: 0'>
              <div><div><b class=r style='z-index: -1'></b></div><b class=g></b></div></section>
            <section style='left: 300px'>
              <div style='z-index: 1'><div><b class=u></b></div></div>
              <div style='z-index: 0'><div><b class=r style='z-index: 9'></b></div></div></section>",
        )
    });
    b.engine.navigate(&b.tab, server.url("layers.test", "/"));
    b.wait_title("layers");
    let seen = b.see(|at| [50, 150, 250, 350].map(|x| color(at(x, 50))));
    assert_eq!(seen, ["another color", "blue", "another color", "blue"]);
    let hit =
        b.js("[50, 150, 250, 350].map((x) => document.elementFromPoint(x, 50).className).join('')");
    assert_eq!(hit, text("gugu"));
    b.close();
}

/// Opens a page process, does something with it, and closes it again.
fn with_process(id: u32, act: impl FnOnce(windows::Win32::Foundation::HANDLE)) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SUSPEND_RESUME, PROCESS_TERMINATE,
    };
    // SAFETY: The handle is open until it is closed here, once.
    unsafe {
        let process = OpenProcess(PROCESS_SUSPEND_RESUME | PROCESS_TERMINATE, false, id).unwrap();
        act(process);
        CloseHandle(process).unwrap();
    }
}

/// A page that is gone before it has handed over what it sends must leave nothing behind. YouTube
/// sends something whenever it is left. Each request that came too late took a whole processor core
/// until the browser was closed (patch 74).
fn stopped_uploads_end(dir: &Path) {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSuspendProcess(process: windows::Win32::Foundation::HANDLE) -> i32;
    }
    let server = Server::start(|_| {
        page(
            "",
            "<title>start</title><script>
            setTimeout(() => fetch('/take', { method: 'POST', body: 'something' }), 1000);
            document.title = 'ready';
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("top.test", "/"));
    b.wait_title("ready");
    let pages = page_processes();
    assert!(!pages.is_empty());
    // The engine asks the window about each request, and gets no answer meanwhile.
    thread::sleep(Duration::from_secs(2));
    for page in &pages {
        // SAFETY: The handle is open and may do this.
        with_process(*page, |p| assert_eq!(unsafe { NtSuspendProcess(p) }, 0));
    }
    // Now it does, and the engine asks the page for what it wants to send.
    b.settle();
    for page in &pages {
        // SAFETY: As above.
        with_process(*page, |p| unsafe {
            windows::Win32::System::Threading::TerminateProcess(p, 1).unwrap();
        });
    }
    b.wait("the browser to come to rest", |b| {
        let (before, until) = (worked(), Instant::now() + Duration::from_secs(1));
        while Instant::now() < until {
            b.turn();
        }
        worked() - before < Duration::from_millis(400)
    });
    // Nor may the server get a part as if it were all of it.
    let seen = server.seen.lock().unwrap().clone();
    assert!(!seen.iter().any(|r| r.starts_with("POST")), "{seen:?}");
    // The engine would wait for the dead page.
    std::mem::forget(b);
}

/// `writing-mode`, as at the side of Myntra and in Japanese (patch 38, D-065). Edge puts every
/// one of these boxes where it is expected here.
fn text_can_run_down(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0; font: 16px/24px Consolas; color: red }
            #place { position: relative; width: 300px; display: flow-root }
            .v { writing-mode: vertical-rl } .l { writing-mode: vertical-lr }
            b { display: inline-block; inline-size: 40px; block-size: 20px; vertical-align: top }
            p { margin: 0 }
            .block { font: 20px/20px Consolas }
            </style><div id=place></div><script>
            const three = '<b class=x></b><b class=x></b><b class=x></b>';
            const lie = html => {
                place.innerHTML = html;
                return [place, ...place.querySelectorAll('.x')].map(e => {
                    const r = e.getBoundingClientRect();
                    return [r.x, r.y, r.width, r.height].map(Math.round).join(' ');
                }).join(' | ').replace('0 0 300 ', '');
            };
            // Every letter is a full block, 11 pixels wide and 20 high.
            const word = n => '\\u2588'.repeat(n);
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    for (name, html, expected) in [
        (
            "lines go from the right",
            "<div class='v x' style='height: 90px'>${three}</div>",
            "90 | 0 0 48 90 | 28 0 20 40 | 28 40 20 40 | 4 0 20 40",
        ),
        (
            "or from the left",
            "<div class='l x' style='height: 90px'>${three}</div>",
            "90 | 0 0 48 90 | 4 0 20 40 | 4 40 20 40 | 28 0 20 40",
        ),
        (
            "with room and borders",
            "<div class='v x' style='padding: 1px 2px 3px 4px; border: solid; border-width: 5px 6px 7px 8px;
                margin: 9px 10px 11px 12px'><b class=x></b></div>",
            "76 | 12 9 44 56 | 28 15 20 40",
        ),
        (
            "in a line",
            "<span class='v x'><b class=x></b></span>",
            "47 | 0 0 24 40 | 4 0 20 40",
        ),
        (
            "at the side",
            "<div class='v x' style='position: absolute; right: 0; top: 0'><b class=x></b></div>
             <p style='height: 60px'></p>",
            "60 | 276 0 24 40 | 280 0 20 40",
        ),
        (
            "in a row",
            "<div style='display: flex'><div class='v x'><b></b></div><div class=x>b</div></div>",
            "40 | 0 0 24 40 | 24 0 9 40",
        ),
        (
            "in a column",
            "<div style='display: flex; flex-direction: column; align-items: flex-start'>
                <div class='v x'><b></b></div><div class=x>b</div></div>",
            "64 | 0 0 24 40 | 0 40 9 24",
        ),
        (
            "in a grid",
            "<div style='display: grid; grid-template-columns: auto 1fr'><div class='v x'><b></b></div>
                <div class=x>b</div></div>",
            "40 | 0 0 24 40 | 24 0 276 40",
        ),
        // The row asks how wide they are before it has a size. The page stopped there (patch 53).
        (
            "in a row as wide as its content",
            "<div style='float: left'><div class=x style='display: flex'>
                <div class='v x'>${word(5)}</div><div class=x>b</div></div></div>",
            "44 | 0 0 33 44 | 0 0 24 44 | 24 0 9 44",
        ),
        (
            "in such a row with lines",
            "<div style='float: left'><div class=x style='display: flex; flex-wrap: wrap'>
                <div class='v x' style='padding: 3px'><b></b></div><div class=x>b</div></div></div>",
            "46 | 0 0 39 46 | 0 0 30 46 | 30 0 9 46",
        ),
        (
            "in such a row in a table",
            "<table cellspacing=0 cellpadding=0><tr><td class=x><div style='display: flex'>
                <div class='v x'><b></b></div></div><td class=x>b</table>",
            "40 | 0 0 24 40 | 0 0 24 40 | 24 0 9 40",
        ),
        (
            "in a table",
            "<table cellspacing=0 cellpadding=0><tr><td class='v x'><b></b><td class=x>b</table>",
            "40 | 0 0 24 40 | 24 0 9 40",
        ),
        (
            "and back",
            "<div class='v x'><div class=x style='writing-mode: horizontal-tb; width: 80px'><b class=x></b></div></div>",
            "24 | 0 0 80 24 | 0 0 80 24 | 0 0 40 20",
        ),
        (
            "ending at the bottom",
            "<div class='v x' style='height: 80px; text-align: end'><b class=x></b></div>",
            "80 | 0 0 24 80 | 4 40 20 40",
        ),
    ] {
        assert_eq!(b.js(&format!("lie(`{html}`)")), text(expected), "{name}");
    }
    // It follows a script.
    b.js("lie(`<div id=box class=x><b class=x></b></div>`); box.style.writingMode = 'vertical-lr'; 0");
    assert_eq!(
        b.js("`${box.offsetWidth} ${box.offsetHeight} ${getComputedStyle(box).writingMode}`"),
        text("24 40 vertical-lr")
    );

    // The letters are where the boxes are: which part of the page is red.
    let ink = |b: &mut Browser| -> Option<[u32; 4]> {
        b.see(|at| {
            let red = |x, y| at(x, y)[1] < 128;
            let columns = (0..300).filter(|&x| (0..200).any(|y| red(x, y)));
            let rows = (0..200).filter(|&y| (0..300).any(|x| red(x, y)));
            let (columns, rows) = (columns.collect::<Vec<_>>(), rows.collect::<Vec<_>>());
            Some([
                *columns.first()?,
                *rows.first()?,
                *columns.last()? + 1,
                *rows.last()? + 1,
            ])
        })
    };
    for (name, html, expected) in [
        (
            "words lie on their side",
            "<div class='v block'>${word(5)}</div>",
            [0, 0, 20, 55],
        ),
        (
            "two lines",
            "<div class='v block' style='height: 60px'>${word(5)} ${word(2)}</div>",
            [0, 0, 40, 55],
        ),
        (
            "turned around",
            "<div class='v block' style='height: 60px; width: 20px; transform: rotate(180deg)'>${word(5)}</div>",
            [0, 5, 20, 60],
        ),
    ] {
        b.js(&format!("place.innerHTML = `{html}`; 0"));
        let found = ink(&mut b).expect(name);
        // The letter is a little higher than its line.
        let near = found.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 3);
        assert!(near, "{name}: {found:?}, not {expected:?}");
    }
}

/// Newspaper columns lie, look and answer as in other browsers (patch 51, D-070). The places are
/// from Edge.
fn text_runs_in_columns(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0 }
            #place { width: 320px; columns: 3; column-gap: 10px; position: relative; font: 16px/20px Consolas }
            p, h2 { margin: 0; font: inherit }
            b { display: block }
            i { position: absolute; width: 10px; height: 10px }
            </style><div id=place></div><script>
            const lines = n => '<span class=x>ab</span><br>'.repeat(n).slice(0, -4);
            const boxes = (...all) => all.map(h => `<b class=x style=\"height: ${h}px\"></b>`).join('');
            // Where the boxes with the class x are, all pieces: from the left, from the top, how wide and high.
            const lie = (style, html) => {
                place.style.cssText = style;
                place.innerHTML = html;
                return place.offsetHeight + ' | ' + [...place.querySelectorAll('.x')].map(e =>
                    [...e.getClientRects()].map(r => [r.x, r.y, r.width, r.height].map(Math.round).join(' ')).join(' + ')
                ).join(' | ');
            };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let numbers = |text: &str| -> Vec<Option<i32>> {
        text.split(' ').map(|part| part.parse().ok()).collect()
    };
    for (name, style, html, expected) in [
        (
            "lines",
            "",
            "${lines(8)}",
            "60 | 0 0 18 19 | 0 20 18 19 | 0 40 18 19 | 110 0 18 19 | 110 20 18 19 | 110 40 18 19 | 220 0 18 19 | 220 20 18 19",
        ),
        (
            "lines as high as asked",
            "height: 50px; column-fill: auto",
            "${lines(9)}",
            "50 | 0 0 18 19 | 0 20 18 19 | 110 0 18 19 | 110 20 18 19 | 220 0 18 19 | 220 20 18 19 | 330 0 18 19 | 330 20 18 19 | 440 0 18 19",
        ),
        (
            "columns as wide as asked",
            "column-count: auto; column-width: 90px",
            "${boxes(20, 20, 20, 20)}",
            "27 | 0 0 100 20 | 0 20 100 7 + 110 0 100 13 | 110 13 100 13 + 220 0 100 7 | 220 7 100 20",
        ),
        (
            "the old names",
            "-webkit-columns: 2; -webkit-column-gap: 20px",
            "${boxes(20, 20)}",
            "20 | 0 0 150 20 | 170 0 150 20",
        ),
        (
            "a gap in percent",
            "column-gap: 10%",
            "${boxes(20, 20, 20)}",
            "20 | 0 0 85 20 | 117 0 85 20 | 235 0 85 20",
        ),
        (
            "two paragraphs, one of them cut",
            "",
            "<p class=x>${lines(1)}</p><p class=x>${lines(5)}</p><p class=x>${lines(2)}</p><p class=x>${lines(4)}</p>",
            "80 | 0 0 100 20 | 0 0 18 19 | 0 20 100 60 + 110 0 100 40 | 0 20 18 19 | 0 40 18 19 | 0 60 18 19 | 110 0 18 19 | 110 20 18 19 | 110 40 100 40 | 110 40 18 19 | 110 60 18 19 | 220 0 100 80 | 220 0 18 19 | 220 20 18 19 | 220 40 18 19 | 220 60 18 19",
        ),
        (
            "no single line left behind",
            "height: 80px; column-fill: auto",
            "<p class=x>${lines(5)}</p><p class=x>${lines(3)}</p>",
            "80 | 0 0 100 80 + 110 0 100 40 | 0 0 18 19 | 0 20 18 19 | 0 40 18 19 | 110 0 18 19 | 110 20 18 19 | 110 40 100 40 + 220 0 100 20 | 110 40 18 19 | 110 60 18 19 | 220 0 18 19",
        ),
        (
            "a paragraph does not start with one line",
            "height: 50px; column-fill: auto",
            "${boxes(30)}<p class=x>${lines(4)}</p>",
            "50 | 0 0 100 30 | 110 0 100 50 + 220 0 100 40 | 110 0 18 19 | 110 20 18 19 | 220 0 18 19 | 220 20 18 19",
        ),
        (
            "boxes that can be cut",
            "",
            "${boxes(100, 20, 30, 60, 10)}",
            "73 | 0 0 100 73 + 110 0 100 27 | 110 27 100 20 | 110 47 100 27 + 220 0 100 3 | 220 3 100 60 | 220 63 100 10",
        ),
        (
            "boxes that stay whole",
            "",
            "<b class=x style='height: 90px; break-inside: avoid'></b><b class=x style='height: 90px; break-inside: avoid'></b><b class=x style='height: 90px; break-inside: avoid'></b><b class=x style='height: 90px; break-inside: avoid'></b>",
            "180 | 0 0 100 90 | 0 90 100 90 | 110 0 100 90 | 110 90 100 90",
        ),
        (
            "the old name for that",
            "",
            "<div class=x style='-webkit-column-break-inside: avoid; margin: 0 0 10px'>${boxes(30, 30)}</div><div class=x style='-webkit-column-break-inside: avoid; margin: 0 0 10px'>${boxes(30, 30)}</div><div class=x style='-webkit-column-break-inside: avoid; margin: 0 0 10px'>${boxes(30, 30)}</div><div class=x style='-webkit-column-break-inside: avoid; margin: 0 0 10px'>${boxes(30, 30)}</div><div class=x style='-webkit-column-break-inside: avoid; margin: 0 0 10px'>${boxes(30, 30)}</div>",
            "130 | 0 0 100 60 | 0 0 100 30 | 0 30 100 30 | 0 70 100 60 | 0 70 100 30 | 0 100 100 30 | 110 0 100 60 | 110 0 100 30 | 110 30 100 30 | 110 70 100 60 | 110 70 100 30 | 110 100 100 30 | 220 0 100 60 | 220 0 100 30 | 220 30 100 30",
        ),
        (
            "margins at a cut",
            "height: 50px; column-fill: auto",
            "<b class=x style='height: 45px; margin: 0 0 20px'></b>${boxes(20)}",
            "50 | 0 0 100 45 | 110 0 100 20",
        ),
        (
            "a border around the cut",
            "",
            "<div class=x style='padding: 10px; border: 2px solid'>${lines(9)}</div>",
            "72 | 0 0 100 72 + 110 0 100 72 + 220 0 100 72 | 12 12 18 19 | 12 32 18 19 | 12 52 18 19 | 122 0 18 19 | 122 20 18 19 | 122 40 18 19 | 232 0 18 19 | 232 20 18 19 | 232 40 18 19",
        ),
        (
            "a heading stays with its text",
            "height: 100px; column-fill: auto",
            "${boxes(70)}<h2 class=x style='break-after: avoid'>T</h2><p class=x>${lines(5)}</p>",
            "100 | 0 0 100 70 | 110 0 100 20 | 110 20 100 80 + 220 0 100 40 | 110 20 18 19 | 110 40 18 19 | 110 60 18 19 | 220 0 18 19 | 220 20 18 19",
        ),
        (
            "a column that starts where asked",
            "",
            "${boxes(20)}<b class=x style='height: 20px; margin: 12px 0; break-before: column'></b>${boxes(20)}",
            "32 | 0 0 100 20 | 110 12 100 20 | 220 0 100 20",
        ),
        (
            "the end of a column in a box",
            "",
            "<div class=x><b class=x style='height: 20px; break-after: column'></b></div>${boxes(20)}",
            "20 | 0 0 100 20 | 0 0 100 20 | 110 0 100 20",
        ),
        (
            "across all columns",
            "",
            "${boxes(30, 30, 30)}<h2 class=x style='column-span: all; margin: 10px 0'>T</h2>${boxes(30, 30, 30, 30)}",
            "110 | 0 0 100 30 | 110 0 100 30 | 220 0 100 30 | 0 40 320 20 | 0 70 100 30 | 0 100 100 10 + 110 70 100 20 | 110 90 100 20 + 220 70 100 10 | 220 80 100 30",
        ),
        (
            "across all columns of a high box",
            "height: 120px",
            "${boxes(30, 30, 30, 30)}<h2 class=x style='column-span: all'>T</h2>${boxes(30, 30, 30, 30, 30, 30)}",
            "120 | 0 0 100 30 | 0 30 100 10 + 110 0 100 20 | 110 20 100 20 + 220 0 100 10 | 220 10 100 30 | 0 40 320 20 | 0 60 100 30 | 0 90 100 30 | 110 60 100 30 | 110 90 100 30 | 220 60 100 30 | 220 90 100 30",
        ),
        (
            "more columns than asked",
            "height: 60px",
            "${boxes(30, 30, 30, 30, 30, 30, 30, 30, 30)}",
            "60 | 0 0 100 30 | 0 30 100 30 | 110 0 100 30 | 110 30 100 30 | 220 0 100 30 | 220 30 100 30 | 330 0 100 30 | 330 30 100 30 | 440 0 100 30",
        ),
        (
            "not higher than allowed",
            "max-height: 60px",
            "${boxes(30, 30, 30, 30, 30, 30, 30, 30)}",
            "60 | 0 0 100 30 | 0 30 100 30 | 110 0 100 30 | 110 30 100 30 | 220 0 100 30 | 220 30 100 30 | 330 0 100 30 | 330 30 100 30",
        ),
        (
            "too high for a column",
            "height: 60px; column-fill: auto",
            "${boxes(20)}<img class=x style='display: block; width: 50px; height: 90px'>${boxes(20)}",
            "60 | 0 0 100 20 | 110 0 50 90 | 220 0 100 20",
        ),
        (
            "a list that scrolls stays whole",
            "",
            "<div class=x style='height: 200px; overflow: auto'></div>${boxes(20)}",
            "200 | 0 0 100 200 | 110 0 100 20",
        ),
        (
            "floats",
            "",
            "<b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b><b class=x style='float: left; width: 40px; height: 30px; margin: 2px'></b>",
            "68 | 2 2 40 30 | 46 2 40 30 | 2 36 40 30 | 46 36 40 30 | 112 2 40 30 | 156 2 40 30 | 112 36 40 30 | 156 36 40 30 | 222 2 40 30 | 266 2 40 30 | 222 36 40 30 | 266 36 40 30",
        ),
        (
            "a box that was moved",
            "",
            "${boxes(30, 30)}<b class=x style='position: relative; top: 5px; left: 7px; height: 30px'></b>${boxes(30, 30, 30)}",
            "60 | 0 0 100 30 | 0 30 100 30 | 117 5 100 30 | 110 30 100 30 | 220 0 100 30 | 220 30 100 30",
        ),
        (
            "placed in a box that was cut",
            "",
            "${boxes(30, 30)}<div class=x style='position: relative; height: 60px'><i class=x style='bottom: 0; right: 0'></i><i class=x style='top: 0'></i></div>",
            "40 | 0 0 100 30 | 0 30 100 10 + 110 0 100 20 | 110 20 100 20 + 220 0 100 40 | 310 30 10 10 | 110 20 10 10",
        ),
        (
            "placed where it would be",
            "",
            "${boxes(30, 30, 30)}<i class=x></i>${boxes(30, 30, 30)}",
            "60 | 0 0 100 30 | 0 30 100 30 | 110 0 100 30 | 110 30 10 10 | 110 30 100 30 | 220 0 100 30 | 220 30 100 30",
        ),
        (
            "a grid",
            "",
            "<div class=x style='display: grid; grid-template-columns: 1fr 1fr'>${boxes(40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40)}</div>",
            "80 | 0 0 100 80 + 110 0 100 80 + 220 0 100 80 | 0 0 50 40 | 50 0 50 40 | 0 40 50 40 | 50 40 50 40 | 110 0 50 40 | 160 0 50 40 | 110 40 50 40 | 160 40 50 40 | 220 0 50 40 | 270 0 50 40 | 220 40 50 40 | 270 40 50 40",
        ),
        (
            "a list in one row",
            "height: 60px; column-fill: auto",
            "<div class=x style='display: flex; flex-wrap: wrap; gap: 10px'><b class=x style='width: 40px; height: 25px'></b><b class=x style='width: 40px; height: 25px'></b><b class=x style='width: 40px; height: 25px'></b><b class=x style='width: 40px; height: 25px'></b><b class=x style='width: 40px; height: 25px'></b><b class=x style='width: 40px; height: 25px'></b></div>",
            "60 | 0 0 100 60 + 110 0 100 25 | 0 0 40 25 | 50 0 40 25 | 0 35 40 25 | 50 35 40 25 | 110 0 40 25 | 160 0 40 25",
        ),
        (
            "a table",
            "height: 50px; column-fill: auto",
            "<table cellspacing=0 cellpadding=0><tr><td>${lines(2)}<td>${lines(1)}<tr><td>${lines(2)}<td>${lines(1)}<tr><td>${lines(2)}<td>${lines(1)}</table>",
            "50 | 0 0 18 19 | 0 20 18 19 | 18 10 18 19 | 110 0 18 19 | 110 20 18 19 | 128 10 18 19 | 220 0 18 19 | 220 20 18 19 | 238 10 18 19",
        ),
        (
            "as wide as the content",
            "width: fit-content; column-width: 50px",
            "${lines(6)}",
            "40 | 0 0 18 19 | 0 20 18 19 | 60 0 18 19 | 60 20 18 19 | 120 0 18 19 | 120 20 18 19",
        ),
        (
            "from right to left",
            "direction: rtl",
            "${boxes(30, 30, 30)}",
            "30 | 220 0 100 30 | 110 0 100 30 | 0 0 100 30",
        ),
        (
            "vertical text",
            "writing-mode: vertical-rl; width: auto; height: 320px",
            "${lines(6)}",
            "320 | 21 0 19 18 | 1 0 19 18 | 21 110 19 18 | 1 110 19 18 | 21 220 19 18 | 1 220 19 18",
        ),
    ] {
        let JSValue::String(found) = b.js(&format!("lie(`{style}`, `{html}`)")) else {
            panic!("{name}: no places");
        };
        // Both round, and letters are a little higher here.
        let (ours, theirs) = (numbers(&found), numbers(expected));
        let near = ours.len() == theirs.len()
            && ours.iter().zip(&theirs).all(|pair| match pair {
                (Some(a), Some(b)) => a.abs_diff(*b) <= 1,
                (a, b) => a == b,
            });
        assert!(near, "{name}: {found}, not {expected}");
    }

    // A later layout uses what is still right, and must come to the same places as a new one.
    b.js("const again = (style, html, change) => {
            lie(style, html);
            change(place);
            const places = () => [place, ...place.querySelectorAll('*')].map(e =>
                [...e.getClientRects()].map(r => [r.x, r.y, r.width, r.height].map(Math.round))
                    + ' ' + e.offsetHeight + ' ' + e.scrollHeight).join(' | ');
            const now = places();
            const html_now = place.innerHTML;
            place.innerHTML = '';
            place.innerHTML = html_now;
            const fresh = places();
            return now === fresh ? 'same' : now + ' ; fresh: ' + fresh;
        }; 0");
    let boxes =
        "${boxes(30)}<div style='padding: 5px'>${lines(4)}</div><p>${lines(3)}</p>${boxes(60)}";
    for change in [
        "e => e.firstElementChild.style.height = '75px'",
        "e => e.firstElementChild.style.display = 'none'",
        "e => e.querySelector('span').textContent = 'a longer text for more lines'",
        "e => e.querySelector('p').style.breakBefore = 'column'",
        "e => e.querySelector('div').style.breakInside = 'avoid'",
        "e => e.querySelector('p').style.columnSpan = 'all'",
        "e => e.style.columnCount = 2",
        "e => e.style.columns = 'auto'",
        "e => e.style.width = '200px'",
        "e => e.style.height = '50px'",
        "e => e.lastElementChild.remove()",
    ] {
        let found = b.js(&format!("again('', `{boxes}`, {change})"));
        assert_eq!(found, text("same"), "{change}");
    }

    // What was cut is one element: for clicks, and for the size that scripts read.
    b.js("lie('', '<div class=x id=cut style=\"position: relative; background: #0f0; height: 90px\"><i id=low style=\"right: 0; bottom: 0; background: #f00\"></i></div>'); 0");
    assert_eq!(
        b.js("[[5, 5], [115, 5], [225, 5], [105, 5], [315, 25]]
            .map(([x, y]) => document.elementFromPoint(x, y).id).join(' ')"),
        text("cut cut cut place low")
    );
    assert_eq!(
        b.js(
            "[cut.offsetHeight, cut.clientHeight, getComputedStyle(cut).height,
            cut.getBoundingClientRect().width].join(' ')"
        ),
        text("90 90 90px 320")
    );
    // It goes to another column when a script moves it, and stays above the box.
    for (top, expected) in [
        ("5px", "90 5 low"),
        ("35px", "200 5 low"),
        ("70px", "310 10 low"),
    ] {
        let found = b.js(&format!(
            "low.style.bottom = 'auto'; low.style.top = '{top}'; var r = low.getBoundingClientRect();
            [Math.round(r.x), Math.round(r.y), document.elementFromPoint(r.x + 5, r.y + 5).id].join(' ')"
        ));
        assert_eq!(found, text(expected), "{top}");
    }
    b.js("low.style.top = 'auto'; low.style.bottom = 0; 0");
    b.js("place.style.columnRule = '4px solid #00f'; 0");
    let colors = b.see(|at| {
        let points = [
            (5, 5),
            (101, 5),
            (105, 5),
            (115, 25),
            (215, 5),
            (225, 5),
            (315, 25),
        ];
        let colors = points.map(|(x, y)| match at(x, y) {
            [0, 255, 0, ..] => 'g',
            [255, 0, 0, ..] => 'r',
            [0, 0, 255, ..] => 'b',
            [255, 255, 255, ..] => 'w',
            _ => '?',
        });
        (colors[0] != 'w').then(|| String::from_iter(colors))
    });
    assert_eq!(colors.as_deref(), Some("gwbgbgr"));

    // Names of the properties that sites use, old and new. A made up one must not count.
    assert_eq!(
        b.js("['columns: 2', '-webkit-column-count: 2', 'column-rule: 1px solid red', 'column-fill: auto',
            'break-inside: avoid', 'page-break-inside: avoid', '-webkit-column-break-inside: avoid',
            'break-before: column', '-webkit-column-break-after: always', 'break-inside: often']
            .map(p => Number(CSS.supports(p))).join('')"),
        text("1111111110")
    );

    // Not only in columns: a page does not scroll beyond its end after something became smaller
    // (patch 52).
    assert_eq!(
        b.js("lie('columns: auto; height: 60px; overflow: auto',
                '<p style=\"height: 155px\">a</p><div><p>b</p></div>');
            const before = place.scrollHeight;
            place.firstElementChild.style.height = '5px';
            before + ' ' + place.scrollHeight"),
        text("175 60")
    );
    // It scrolls as far as a script puts something in it.
    assert_eq!(
        b.js("lie('columns: auto; height: 60px; overflow: auto',
                '<div style=\"position: relative\"><p>a</p><i id=low></i></div>');
            ['150px', '5px'].map(top => { low.style.top = top; return place.scrollHeight }).join(' ')"),
        text("160 60")
    );
}

/// Bars at the edge of pages and of the lists in them (patch 39, D-066).
fn scroll_bars_work(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0; height: 3000px }
            #list { position: absolute; left: 100px; top: 100px; width: 200px; height: 300px; overflow: auto }
            #list div { height: 1500px }
            </style><div id=list><div></div></div><script>
            var heard = '';
            for (const name of ['mousedown', 'mouseup', 'click', 'pointerdown'])
                addEventListener(name, () => heard += name + ' ');
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // Where a bar is gray, from top to bottom: its two arrows and what is held.
    let gray = |b: &mut Browser, x: u32| -> Vec<(u32, u32)> {
        b.see(move |at| {
            let mut found: Vec<(u32, u32)> = Vec::new();
            for y in (0..600).filter(|&y| at(x, y)[0] < 200) {
                match found.last_mut() {
                    Some((_, end)) if *end + 1 >= y => *end = y,
                    _ => found.push((y, y)),
                }
            }
            found
        })
    };
    let thumb = |b: &mut Browser, x: u32| -> (u32, u32) {
        let mut parts = gray(b, x);
        parts.sort_by_key(|(from, to)| from.abs_diff(*to));
        parts.pop().expect("a bar")
    };
    let near = |a: (u32, u32), b: (u32, u32)| a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1;
    // The list shows a fifth of what is in it, and so does its bar between the two buttons.
    let (page_at, list_at) = (794, 294);
    assert!(
        near(thumb(&mut b, list_at), (114, 167)),
        "{:?}",
        gray(&mut b, list_at)
    );
    assert!(
        near(thumb(&mut b, page_at), (14, 127)),
        "{:?}",
        gray(&mut b, page_at)
    );
    assert_eq!(gray(&mut b, list_at).len(), 3);

    // It moves with the content.
    b.js("list.scrollTop = 1200; scrollTo(0, 1200); 0");
    assert!(
        near(thumb(&mut b, page_at), (243, 357)),
        "{:?}",
        gray(&mut b, page_at)
    );
    b.js("scrollTo(0, 0); 0");
    assert!(
        near(thumb(&mut b, list_at), (332, 385)),
        "{:?}",
        gray(&mut b, list_at)
    );
    b.js("list.scrollTop = 0; 0");

    // The buttons at its ends, and the place between.
    let offsets = |b: &mut Browser| b.js("`${Math.round(list.scrollTop)} ${scrollY}`");
    b.click(294., 393.);
    assert_eq!(offsets(&mut b), text("100 0"));
    b.click(294., 106.);
    assert_eq!(offsets(&mut b), text("0 0"));
    b.click(294., 300.);
    assert_eq!(offsets(&mut b), text("270 0"));
    b.click(794., 594.);
    assert_eq!(offsets(&mut b), text("270 100"));
    b.click(794., 6.);
    assert_eq!(offsets(&mut b), text("270 0"));
    b.js("list.scrollTop = 0; 0");

    // It can be held and moved, also when the mouse leaves it.
    let press = |b: &mut Browser, action, x, y| {
        let at = DevicePoint::new(x, y);
        let event = MouseButtonEvent::new(action, MouseButton::Primary, at.into());
        b.tab.notify_input_event(InputEvent::MouseButton(event));
    };
    let go = |b: &mut Browser, x, y| {
        let at = DevicePoint::new(x, y);
        b.tab
            .notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(at.into())));
    };
    go(&mut b, 294., 130.);
    press(&mut b, MouseButtonAction::Down, 294., 130.);
    go(&mut b, 400., 239.);
    b.wait("the list to follow", |b| offsets(b) == text("601 0"));
    press(&mut b, MouseButtonAction::Up, 400., 239.);
    go(&mut b, 400., 140.);
    b.settle();
    assert_eq!(offsets(&mut b), text("601 0"));
    // A button that is held down goes on until it is let go.
    b.js("list.scrollTop = 0; 0");
    press(&mut b, MouseButtonAction::Down, 294., 393.);
    b.wait("the list to go on", |b| {
        b.js("String(list.scrollTop >= 500)") == text("true")
    });
    press(&mut b, MouseButtonAction::Up, 294., 393.);
    let end = offsets(&mut b);
    b.settle();
    assert_eq!(offsets(&mut b), end);
    // Beside the thumb it stops when the thumb has come to the mouse.
    b.js("list.scrollTop = 0; 0");
    press(&mut b, MouseButtonAction::Down, 294., 250.);
    b.settle();
    let (from, to) = thumb(&mut b, list_at);
    assert!(from <= 250 && to >= 250, "{from} to {to}");
    press(&mut b, MouseButtonAction::Up, 294., 250.);
    // The page hears nothing of all this, and of a click beside a bar what it always heard.
    assert_eq!(b.js("heard"), text(""));
    b.click(280., 200.);
    assert_eq!(b.js("heard"), text("pointerdown mousedown mouseup click "));

    // Not where the page wants none, where nothing can scroll, or where only a script may.
    b.js("scrollTo(0, 0); 0");
    for style in [
        "scrollbar-width: none",
        "overflow: hidden",
        "height: 1600px",
    ] {
        b.js(&format!(
            "list.style.cssText = '{style}'; list.scrollTop = 0; 0"
        ));
        assert_eq!(gray(&mut b, list_at), [], "{style}");
        b.click(294., 393.);
        assert_eq!(b.js("String(list.scrollTop)"), text("0"), "{style}");
    }
    // In the colors that the page asks for, and below what the page puts over the list.
    b.js("list.style.cssText = 'scrollbar-color: red blue'; list.scrollTop = 0; 0");
    let seen = b.see(|at| (color(at(294, 130)), color(at(294, 250))));
    assert_eq!(seen, ("red", "blue"));
    b.js("document.body.insertAdjacentHTML('beforeend', `<div style='position: absolute; left: 280px;
        top: 200px; width: 100px; height: 100px; background: rgb(0 128 0)'></div>`); 0");
    assert_eq!(b.see(|at| at(294, 250)), [0, 128, 0, 255]);
}

/// A page that is busy with its scripts goes on scrolling (patch 41, D-067), and one that wants
/// the wheel for itself still gets it.
fn busy_pages_go_on_scrolling(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<!doctype html><title>start</title><style>
            body { margin: 0; height: 9000px; background: linear-gradient(red 300px, blue 300px) }
            </style><script>
            var heard = 0, keeps = false;
            addEventListener('wheel', e => { heard++; if (keeps) e.preventDefault() }, { passive: false });
            const work = ms => { const end = performance.now() + ms; while (performance.now() < end); };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let turn = |b: &mut Browser, y| {
        let delta = WheelDelta {
            x: 0.0,
            y,
            z: 0.0,
            mode: WheelMode::DeltaPixel,
        };
        let at = DevicePoint::new(400.0, 300.0);
        let event = WheelEvent::new(delta, at.into(), Default::default());
        b.tab.notify_input_event(InputEvent::Wheel(event));
    };
    assert_eq!(b.color(), "red");
    turn(&mut b, -10.0);
    b.wait("the page to scroll", |b| {
        b.js("String(scrollY)") == text("10")
    });
    // Its scripts work for five seconds. The page scrolls long before they have ended.
    b.tab
        .evaluate_javascript("setTimeout(() => work(5000), 0); 0", |_| {});
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(300) {
        b.turn();
    }
    turn(&mut b, -400.0);
    b.wait("the busy page to scroll", |b| b.color_now() == "blue");
    let took = began.elapsed();
    assert!(took < Duration::from_secs(3), "only after {took:?}");
    b.wait("the page to hear of it", |b| {
        b.js("`${scrollY} ${heard}`") == text("410 2")
    });

    // The next turn of the wheel asks the page again, and it can keep it.
    b.js("keeps = true; 0");
    b.settle();
    for _ in 0..3 {
        turn(&mut b, -100.0);
    }
    // Turns that wait together arrive as one.
    b.wait("the page to hear the wheel", |b| {
        b.js("String(heard > 2)") == text("true")
    });
    b.settle();
    assert_eq!(b.js("String(scrollY)"), text("410"));
}

/// Two fingers on a touchpad enlarge a page like a glass, without laying it out anew, and the next
/// page has its usual size again (D-089).
fn two_fingers_enlarge_a_page(dir: &Path) {
    let server = Server::start(|path| {
        let title = if path == "/next" { "next" } else { "start" };
        page(
            "",
            &format!(
                "<title>{title}</title><style>body {{ margin: 0; background: blue }}
                div {{ width: 100px; height: 100px; background: red }}</style><div></div>"
            ),
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let beside = |b: &mut Browser| b.see(|at| at(150, 150));
    assert_eq!(beside(&mut b), [0, 0, 255, 255]);
    let width = b.js("String(innerWidth)");
    b.tab.adjust_pinch_zoom(2.0, DevicePoint::zero());
    b.wait("the page to be larger", |b| beside(b) == [255, 0, 0, 255]);
    assert_eq!(b.tab.pinch_zoom(), 2.0);
    assert_eq!(b.js("String(innerWidth)"), width);
    assert_eq!(b.tab.page_zoom(), 1.0);
    // It never gets smaller than it is.
    b.tab.adjust_pinch_zoom(0.1, DevicePoint::zero());
    b.wait("the page as it was", |b| beside(b) == [0, 0, 255, 255]);
    b.tab.adjust_pinch_zoom(3.0, DevicePoint::zero());
    b.wait("the page to be larger", |b| beside(b) == [255, 0, 0, 255]);
    b.engine.navigate(&b.tab, server.url("plain.test", "/next"));
    b.wait_title("next");
    b.wait("the usual size", |b| beside(b) == [0, 0, 255, 255]);
    assert_eq!(b.tab.pinch_zoom(), 1.0);
}

/// Long texts end with "…" where they are cut, as on GitHub, or after some lines, as on Reddit
/// (patches 26 and 27, D-061).
fn long_texts_end_with_dots(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>start</title><style>
            body { margin: 0; font: 20px/20px Consolas; color: red }
            #place { width: 100px }
            .cut { overflow: hidden; white-space: nowrap; text-overflow: ellipsis }
            .lines { overflow: hidden; display: -webkit-box; -webkit-line-clamp: 2;
                -webkit-box-orient: vertical }
            p { margin: 0 }
            b { display: inline-block; vertical-align: top; width: 40px; height: 20px; background: blue }
            </style><div id=place></div><script>
            // Every letter is a full block, 11 pixels wide.
            const word = (letters, times = 1) => Array(times).fill('\\u2588'.repeat(letters)).join(' ');
            const show = html => { place.style = ''; place.innerHTML = html };
            </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // Where the letters of a line begin and end, and where the dots beside them do.
    type Ink = Option<(u32, u32)>;
    let seen = |b: &mut Browser, line: u32| -> (Ink, Ink) {
        b.see(move |at| {
            let ink = |rows: std::ops::Range<u32>, but: Ink| {
                let mut found = (0..400).filter(|&x| {
                    but.is_none_or(|(from, to)| x < from || x > to)
                        && rows.clone().any(|y| at(x, line * 20 + y)[1] < 128)
                });
                let first = found.next()?;
                Some((first, found.last().unwrap_or(first)))
            };
            let letters = ink(8..9, None);
            (letters, ink(8..17, letters))
        })
    };
    let near = |found: Ink, expected: Ink| match (found, expected) {
        (Some(a), Some(b)) => a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1,
        (a, b) => a == b,
    };
    // The page, the line, its letters, and between which places its dots are.
    let (left, all, none) = (Some((0, 87)), Some((0, 98)), None);
    for (name, html, line, letters, dots) in [
        (
            "cut",
            "<div class=cut>${word(20)}</div>",
            0,
            left,
            Some((88, 99)),
        ),
        (
            "words",
            "<div class=cut>${word(3, 5)}</div>",
            0,
            Some((0, 76)),
            Some((88, 99)),
        ),
        ("fits", "<div class=cut>${word(9)}</div>", 0, all, none),
        (
            "not hidden",
            "<div class=cut style='overflow: visible'>${word(20)}</div>",
            0,
            Some((0, 219)),
            none,
        ),
        (
            "without",
            "<div class=cut style='text-overflow: clip'>${word(20)}</div>",
            0,
            Some((0, 99)),
            none,
        ),
        (
            "own sign",
            "<div class=cut style='text-overflow: \"--\"'>${word(20)}</div>",
            0,
            Some((0, 76)),
            Some((77, 99)),
        ),
        (
            "link",
            "<div class=cut><a><i style='font-style: normal'>${word(20)}</i></a></div>",
            0,
            left,
            Some((88, 99)),
        ),
        (
            "from the right",
            "<div class=cut dir=rtl>${word(20)}</div>",
            0,
            Some((12, 99)),
            Some((0, 11)),
        ),
        (
            "picture",
            "<div class=cut>${word(6)}<b></b></div>",
            0,
            Some((0, 65)),
            Some((66, 77)),
        ),
        (
            "moved picture",
            "<div class=cut>${word(6)}<b style='position: relative'></b></div>",
            0,
            Some((0, 65)),
            Some((66, 77)),
        ),
        (
            "beside a block",
            "<div class=cut><p>x</p>${word(20)}</div>",
            1,
            left,
            Some((88, 99)),
        ),
        (
            "one letter",
            "<div class=cut style='width: 9px'>${word(20)}</div>",
            0,
            Some((0, 8)),
            none,
        ),
        (
            "lines",
            "<div class=lines>${word(8, 4)}</div>",
            1,
            left,
            Some((88, 99)),
        ),
        (
            "line above",
            "<div class=lines>${word(8, 4)}</div>",
            0,
            left,
            none,
        ),
        (
            "full lines",
            "<div class=lines>${word(9, 4)}</div>",
            1,
            left,
            Some((88, 99)),
        ),
        (
            "inline",
            "<span class=lines>${word(8, 4)}</span>",
            1,
            left,
            Some((88, 99)),
        ),
        (
            "paragraphs",
            "<div class=lines><p>${word(8)}</p><p>${word(8, 3)}</p></div>",
            1,
            left,
            Some((88, 99)),
        ),
        (
            "two lines",
            "<div class=lines>${word(8, 2)}</div>",
            1,
            left,
            none,
        ),
    ] {
        b.js(&format!("show(`{html}`); 0"));
        let (found, beside) = seen(&mut b, line);
        assert!(near(found, letters), "{name}: {found:?}");
        let fine = match (beside, dots) {
            (Some(a), Some(b)) => a.0 >= b.0 && a.1 <= b.1,
            (a, b) => a == b,
        };
        assert!(fine, "{name}: {found:?}, dots {beside:?}");
    }

    // What floats stays where it is.
    b.js("show(`<div class=cut><b style='float: right'></b>${word(20)}</div>`); 0");
    assert_eq!(b.see(|at| color(at(95, 10))), "blue");
    assert!(near(seen(&mut b, 1).0, left));

    // Pages can still find out that something is missing, and links work up to the end.
    b.js("show(`<div class=cut><a href='/x'>${word(20)}</a></div>`); 0");
    assert_eq!(
        b.js("place.firstChild.clientWidth + ' ' + place.firstChild.scrollWidth"),
        text("100 220")
    );
    assert_eq!(b.js("document.elementFromPoint(94, 10).tagName"), text("A"));

    // More space, and less again.
    for (width, letters) in [("300px", Some((0, 219))), ("100px", left)] {
        b.js(&format!("place.style.width = '{width}'; 0"));
        assert!(near(seen(&mut b, 0).0, letters), "{width}");
    }

    // "Show more" shows all lines without the dots.
    b.js("show(`<div class=lines><p>${word(8, 4)}</p></div>`); 0");
    let height = "place.clientHeight + ' ' + (place.firstChild.scrollHeight >= 80)";
    assert_eq!(b.js(height), text("40 true"));
    assert!(seen(&mut b, 1).1.is_some());
    b.js("place.firstChild.style.webkitLineClamp = 'none'; 0");
    assert_eq!(b.js(height), text("80 true"));
    assert_eq!(seen(&mut b, 1).1, none);
}

/// A page brings a film in pieces, as YouTube does: it plays, waits for the next piece, ends,
/// jumps, and changes its kind in the middle (patch 19, D-058).
fn films_in_pieces_play(dir: &Path) {
    let server = Server::start(|path| match path {
        "/" => page(
            "",
            "<title>start</title><body style='margin: 0'>
            <video id=v muted style='display: block'></video><video id=other></video><script>
            const MP4 = 'video/mp4; codecs=\"avc1.4D400D\"', VP9 = 'video/webm; codecs=\"vp9\"';
            const AAC = 'audio/mp4; codecs=\"mp4a.40.2\"';
            const seen = [], log = (target, name, ...events) => events.forEach(event =>
                target.addEventListener(event, () => seen.push(name + event)));
            const attempt = f => { try { f(); return 'fine'; } catch (e) { return e.name; } };
            // The start of a film, and its pieces.
            const cut = data => {
                const bytes = new Uint8Array(data), places = [0];
                for (let i = 4; i < bytes.length - 4; i++)
                    if (bytes[i] == 109 && bytes[i + 1] == 111 && bytes[i + 2] == 111
                        && bytes[i + 3] == 102) places.push(i - 4);
                return places.map((from, n) => bytes.subarray(from, places[n + 1]));
            };
            const add = (buffer, data) => new Promise(done => {
                buffer.addEventListener('updateend', done, { once: true });
                buffer.appendBuffer(data);
            });
            log(v, '', 'loadedmetadata', 'durationchange', 'canplay', 'waiting', 'seeked', 'ended');
            const source = new MediaSource();
            log(source, '', 'sourceopen', 'sourceended', 'sourceclose');
            const address = URL.createObjectURL(source);
            let picture, sound, pictures, tones, early, wrong, twice, ready = false;
            source.onsourceopen = async () => {
                if (picture) return;
                URL.revokeObjectURL(address);
                wrong = attempt(() => source.addSourceBuffer('video/mp4; codecs=\"hvc1\"'));
                picture = source.addSourceBuffer(MP4);
                sound = source.addSourceBuffer(AAC);
                log(picture, 'picture ', 'updatestart', 'update', 'updateend', 'error', 'abort');
                const get = name => fetch(name).then(answer => answer.arrayBuffer()).then(cut);
                [pictures, tones] = [await get('/h264'), await get('/aac')];
                picture.appendBuffer(pictures[0]);
                twice = attempt(() => picture.appendBuffer(pictures[0]));
                await new Promise(done => picture.onupdateend = done);
                early = seen.join();
                await add(sound, tones[0]);
                source.duration = 4;
                for (const n of [1, 2]) {
                    await add(picture, pictures[n]);
                    await add(sound, tones[n]);
                }
                ready = true;
            };
            v.src = address;
            // Only one element can have it.
            const second = () => { other.src = address; };
            </script>",
        ),
        "/h264" => [&b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"[..], H264].concat(),
        "/aac" => [&b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"[..], AAC].concat(),
        "/vp9" => [&b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"[..], VP9].concat(),
        _ => page("", ""),
    });
    const H264: &[u8] = include_bytes!("media/pieces-h264.mp4");
    const AAC: &[u8] = include_bytes!("media/pieces-aac.mp4");
    const VP9: &[u8] = include_bytes!("media/pieces-vp9.webm");
    let mut b = Browser::start("standard", dir);
    // Which second of the film is on the screen. Each is a little brighter.
    let second = |b: &mut Browser| {
        let [r, g, b, _] = b.pixel();
        (0..4)
            .find(|n| {
                let light = ((24 + 15 * n) * 255 / 219) as u8;
                [r, g, b].iter().all(|p| p.abs_diff(light) < 8)
            })
            .unwrap_or_else(|| panic!("{r} {g} {b}"))
    };
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait("the first pieces", |b| {
        b.js("String(typeof ready != 'undefined' && ready && v.readyState)") == text("4")
    });
    assert_eq!(
        b.js("wrong + ' ' + twice"),
        text("NotSupportedError InvalidStateError")
    );
    assert_eq!(
        b.js("early"),
        text("sourceopen,picture updatestart,picture update,picture updateend")
    );
    assert_eq!(
        b.js("[MP4, AAC, 'video/mp4; codecs=\"hvc1\"', 'video/webm; codecs=\"opus\"', MP4 + '; width=99999']
              .map(MediaSource.isTypeSupported).join()"),
        text("true,true,false,false,false")
    );
    assert_eq!(
        b.js("v.videoWidth + 'x' + v.videoHeight + ' ' + v.duration"),
        text("320x240 4")
    );
    assert_eq!(
        b.js(
            "[source.sourceBuffers.length, source.activeSourceBuffers.length, v.buffered.length,
               v.buffered.start(0), v.buffered.end(0) > 1.7 && v.buffered.end(0) < 2.1,
               v.seekable.end(0), picture.buffered.end(0)].join()"
        ),
        text("2,2,1,0,true,4,2")
    );
    assert_eq!(second(&mut b), 0);

    // It stops where the pieces end, says so, and goes on when more come.
    b.js("v.play(); 0");
    b.wait("the end of the pieces", |b| {
        b.js("String(seen.includes('waiting'))") == text("true")
    });
    assert_eq!(
        b.js(
            "String(v.readyState == 2 && !v.paused && v.currentTime > 1.6 && v.currentTime < 2.1)"
        ),
        text("true")
    );
    assert_eq!(second(&mut b), 1);
    b.js("(async () => {
        for (const n of [3, 4]) { await add(picture, pictures[n]); await add(sound, tones[n]); }
        for (const more of tones.slice(5)) await add(sound, more);
        source.endOfStream();
    })(); 0");
    b.wait("the end", |b| b.js("String(v.ended)") == text("true"));
    assert_eq!(second(&mut b), 3);
    assert_eq!(
        b.js(
            "String(source.readyState == 'ended' && seen.includes('sourceended')
              && v.currentTime == v.duration && v.duration > 3.9 && v.duration < 4.2)"
        ),
        text("true")
    );

    // While the window takes no pictures, the page sends no more: they would pile up (patch 21).
    b.js("v.currentTime = 0; v.play(); 0");
    b.wait("the start again", |b| {
        b.js("String(v.currentTime > 0.2 && !v.ended)") == text("true")
    });
    b.js(
        "const shown = () => v.getVideoPlaybackQuality().totalVideoFrames;
          window.sent = null;
          setTimeout(() => { const before = shown();
              setTimeout(() => sent = shown() - before, 700); }, 100); 0",
    );
    std::thread::sleep(Duration::from_secs(1));
    b.wait("the count", |b| {
        b.js("String(sent != null)") == text("true")
    });
    assert_eq!(b.js("sent < 5 ? 'few' : String(sent)"), text("few"));
    b.js("v.pause(); 0");

    // To a place that the page took away. It is there again after a moment.
    b.js(
        "picture.addEventListener('updateend', () => v.currentTime = 2.2, { once: true });
          seen.length = 0; picture.remove(2, 3); 0",
    );
    b.wait("the jump", |b| b.js("String(v.seeking)") == text("true"));
    b.settle();
    assert_eq!(
        b.js("[v.seeking, v.readyState, source.readyState, v.buffered.length, seen.includes('seeked')].join()"),
        text("true,1,open,2,false")
    );
    b.js("add(picture, pictures[3]); 0");
    b.wait("the piece", |b| b.js("String(v.seeking)") == text("false"));
    assert_eq!(second(&mut b), 2);

    // Another kind of film, where Windows has a decoder for it. It comes with its store, so the
    // sandbox has to be told where it is.
    let [vp9, av1, dolby] = aegis::sandbox::has_store_decoders();
    assert_eq!(
        b.js(
            "[VP9, 'video/mp4; codecs=\"av01.0.12M.08\"'].map(MediaSource.isTypeSupported).join()"
        ),
        text(&format!("{vp9},{av1}"))
    );
    if dolby {
        let kinds = "['ac-3', 'ec-3'].map(k => MediaSource.isTypeSupported(`audio/mp4; codecs=\"${k}\"`)).join()";
        assert_eq!(b.js(kinds), text("true,true"));
    }
    if vp9 {
        b.js("(async () => {
            picture.changeType(VP9);
            await add(picture, await fetch('/vp9').then(answer => answer.arrayBuffer()));
            v.currentTime = 1.5;
        })(); 0");
        b.wait("the other kind", |b| {
            b.js("String(v.currentTime == 1.5 && !v.seeking)") == text("true")
        });
        assert_eq!(second(&mut b), 1);
    }

    // What is not a film stops it, and leaving it closes everything.
    b.js("second(); 0");
    b.wait("the refusal", |b| {
        b.js("String(other.error?.code)") == text("4")
    });
    b.js("seen.length = 0; picture.changeType(MP4); picture.appendBuffer(new Uint8Array(64).fill(60)); 0");
    b.wait("the error", |b| b.js("String(v.error?.code)") == text("3"));
    assert_eq!(b.js("source.readyState"), text("ended"));
    assert_eq!(
        b.js("seen.filter(name => name.startsWith('picture')).join()"),
        text("picture updatestart,picture error,picture updateend")
    );
    b.js("v.removeAttribute('src'); v.load(); 0");
    b.wait("the close", |b| {
        b.js("String(seen.includes('sourceclose'))") == text("true")
    });
    assert_eq!(
        b.js(
            "[source.readyState, source.sourceBuffers.length, source.duration,
               attempt(() => picture.remove(0, 1))].join()"
        ),
        text("closed,0,NaN,InvalidStateError")
    );
}

/// A tab that nobody looks at gives its memory back only if the user loses nothing by it (D-090).
fn tabs_rest_only_if_nothing_is_lost(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>start</title><form method=post action=/sent><input id=name value=usual>
            <input id=box type=checkbox checked><textarea id=long>usual</textarea>
            <input type=hidden value=x></form><div id=text contenteditable></div>
            <iframe id=frame srcdoc='<input>'></iframe><audio id=film></audio>",
        )
    });
    let mut b = Browser::start("standard", dir);
    let open = |b: &mut Browser| {
        b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
        b.wait("the page", |b| {
            b.js("location.pathname + (window.film ? '' : '?')") == text("/")
                && !b.engine.is_loading(&b.tab)
        });
    };
    let rests = |b: &mut Browser| {
        b.rests = 0;
        b.engine.may_rest(&b.tab);
        // The page answers in the order in which it was asked.
        b.js("0");
        b.rests == 1
    };
    open(&mut b);
    assert!(rests(&mut b), "a page that nobody used");
    b.js("document.title = 'start'; scrollTo(0, 5); 0");
    assert!(rests(&mut b), "a page that changed itself");
    for (use_it, undo) in [
        (
            "document.getElementById('name').value = 'typed'",
            "document.getElementById('name').value = 'usual'",
        ),
        ("box.checked = false", "box.checked = true"),
        ("long.value = 'typed'", "long.value = 'usual'"),
        ("text.textContent = 'typed'", "text.textContent = ''"),
        ("frame.focus()", "frame.blur()"),
        ("onbeforeunload = () => 'wait'", "onbeforeunload = null"),
        (
            "Object.defineProperty(film, 'paused', { value: false, configurable: true })",
            "delete film.paused",
        ),
    ] {
        b.js(&format!("{use_it}; 0"));
        assert!(!rests(&mut b), "{use_it}");
        b.js(&format!("{undo}; 0"));
        assert!(rests(&mut b), "{undo}");
    }
    // Asking for the answer to a form again would show something else, or send it twice.
    b.js("document.forms[0].submit(); 0");
    b.wait("its answer", |b| {
        b.js("location.pathname") == text("/sent") && !b.engine.is_loading(&b.tab)
    });
    assert!(!rests(&mut b), "the answer to a form");
    open(&mut b);
    assert!(rests(&mut b), "the page after it");
}

/// What a server sends of a film of three seconds with sound.
fn part_of_clip(request: &str) -> Vec<u8> {
    const CLIP: &[u8] = include_bytes!("media/clip.mp4");
    let from: usize = request
        .lines()
        .find_map(|line| {
            let line = line.to_lowercase();
            let range = line.strip_prefix("range: bytes=")?;
            range.split('-').next()?.parse().ok()
        })
        .unwrap_or(0);
    let size = CLIP.len();
    let head = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\n\
         Content-Length: {}\r\nContent-Range: bytes {from}-{}/{size}\r\n\
         Connection: close\r\n\r\n",
        size - from,
        size - 1,
    );
    [head.as_bytes(), &CLIP[from..]].concat()
}

/// Nobody waits for a page that is not shown, so it gets the cool cores of the processor, unless
/// somebody hears it (D-094).
fn hidden_pages_take_less_power(dir: &Path) {
    let server = Server::listen(|mut stream, _| {
        let request = read_request(&mut stream);
        let _ = stream.write_all(&match request.contains("/clip.mp4") {
            true => part_of_clip(&request),
            false => page(
                "",
                "<title>start</title><audio id=a src=/clip.mp4 loop></audio>",
            ),
        });
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("start");
    let page = *page_processes().last().unwrap();
    // Not even while it loads, when it is not shown yet.
    for number in 0..12 {
        b.engine
            .navigate(&b.tab, server.url("127.0.0.1", &format!("/{number}")));
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_millis(150) {
            b.turn();
            assert_eq!(power_of(page), Power::Full);
        }
    }
    b.wait_title("start");
    b.tab.hide();
    b.wait("less power", |_| power_of(page) == Power::Less);
    b.tab.show();
    b.wait("full power", |_| power_of(page) == Power::Full);
    // The user hears it in another tab.
    b.click(5.0, 5.0);
    b.js("a.volume = 0.02; a.play(); 0");
    b.wait("the sound", |b| {
        b.js("String(a.currentTime > 0.2)") == text("true")
    });
    b.tab.hide();
    let hidden = Instant::now();
    while hidden.elapsed() < Duration::from_secs(4) {
        b.turn();
        assert_eq!(power_of(page), Power::Full);
    }
    b.js("a.pause(); 0");
    b.wait("less power", |_| power_of(page) == Power::Less);
}

/// A film with sound plays, jumps and ends, but makes no sound before the user has clicked (D-052).
fn sound_and_video_play(dir: &Path) {
    let server = Server::listen(|mut stream, seen| {
        let request = read_request(&mut stream);
        let path = request.split(' ').nth(1).unwrap_or("").to_owned();
        let clip = part_of_clip(&request);
        seen.lock().unwrap().push(request);
        let answer = match path.as_str() {
            "/clip.mp4" => clip,
            "/" => page(
                "",
                "<title>start</title><body style='margin: 0'>
                <video id=v src=/clip.mp4 style='display: block'></video>
                <video id=loud src=/clip.mp4 autoplay></video>
                <video id=bad src=/bad.mp4></video>
                <video id=bar src=/clip.mp4 controls muted
                    style='position: absolute; left: 0; top: 350px; width: 400px; height: 200px'></video>
                <script>var played = ''; v.volume = 0.02; loud.volume = 0.02;
                const play = () => v.play().then(() => played = 'yes', e => played = e.name);
                </script>",
            ),
            _ => page("", "this is not a film"),
        };
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait("the films", |b| {
        b.js(
            "String(window.v?.readyState + '' + window.loud?.readyState + window.bad?.error?.code)",
        ) == text("444")
    });
    assert_eq!(b.js("v.videoWidth + 'x' + v.videoHeight"), text("64x64"));
    assert_eq!(
        b.js("v.canPlayType('video/webm') + v.canPlayType('video/mp4')"),
        text("maybe")
    );
    let request = server.asked_for("/clip.mp4").unwrap().to_lowercase();
    assert!(request.contains("range: bytes=0-"), "{request}");

    // Not by itself, and not when the page asks.
    b.js("play(); 0");
    b.wait("an answer", |b| b.js("played") != text(""));
    assert_eq!(
        b.js("played + v.paused + loud.paused"),
        text("NotAllowedErrortruetrue")
    );
    // A silent film may.
    b.js("v.muted = true; play(); 0");
    b.wait("the film", |b| {
        b.js("String(v.currentTime > 0.3)") == text("true")
    });
    // Asking again changes nothing.
    b.js("play(); 0");
    b.wait("more of the film", |b| {
        b.js("String(v.currentTime > 0.7)") == text("true")
    });
    b.js("v.pause(); 0");
    assert_eq!(b.color(), "red");

    // Now with sound. The time comes from the speakers, or from the clock where there are none.
    b.click(300.0, 300.0);
    b.js("played = ''; v.muted = false; v.currentTime = 1.8; play(); 0");
    b.wait("the film", |b| {
        b.js("String(v.currentTime > 2)") == text("true")
    });
    assert_eq!(b.js("played"), text("yes"));
    assert_eq!(b.color(), "blue");
    b.wait("the end", |b| b.js("String(v.ended)") == text("true"));
    assert_eq!(
        b.js("String(v.currentTime == v.duration && v.duration > 2.9)"),
        text("true")
    );

    // The controls of the browser: play, the place in the film, and the full screen.
    b.click(20.0, 530.0);
    b.wait("play", |b| b.js("String(bar.paused)") == text("false"));
    b.click(20.0, 530.0);
    b.wait("pause", |b| b.js("String(bar.paused)") == text("true"));
    b.js("bar.currentTime = 0; 0");
    b.wait("the start", |b| {
        b.js("String(!bar.seeking && bar.currentTime == 0)") == text("true")
    });
    b.click(100.0, 530.0);
    b.wait("the place", |b| {
        b.js("String(bar.currentTime > 0.5 && bar.currentTime < 2.5)") == text("true")
    });
    b.js("bar.muted = false; bar.volume = 1; 0");
    b.click(320.0, 530.0);
    b.wait("the volume", |b| {
        b.js("String(bar.volume < 0.95)") == text("true")
    });
    b.click(376.0, 530.0);
    b.wait("the full screen", |b| {
        b.js("String(document.fullscreenElement === bar)") == text("true")
    });
}

/// Every kind of request that a page can make to a tracker, and one that is redirected there.
fn ads_are_blocked(id: &str, dir: &Path) {
    let port = Arc::new(Mutex::new(0));
    let own = port.clone();
    let server = Server::start(move |path| {
        let port = *own.lock().unwrap();
        let tracker = format!("http://static.hotjar.com:{port}");
        match path {
            "/page" | "/again" => page(
                "",
                &format!(
                    "<title>ready</title><link rel=stylesheet href='{tracker}/style'>
                    <script>var ran = 0, failed = 0;</script>
                    <script src='{tracker}/script' onerror='failed++'></script>
                    <script src='/hop' onerror='failed++'></script>
                    <script src='http://other.test:{port}/fine'></script>
                    <img src='{tracker}/image' onerror='failed++'>
                    <iframe id=ad src='{tracker}/frame'></iframe>
                    <iframe src='http://other.test:{port}/inside'></iframe>
                    <script>fetch('{tracker}/fetch', {{mode: 'no-cors'}}).catch(() => failed++);
                    new Worker('/worker');</script>"
                ),
            ),
            "/inside" => page("", &format!("<img src='{tracker}/nested'>")),
            "/worker" => format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nConnection: close\r\n\r\nfetch('{tracker}/work', {{mode: 'no-cors'}}).catch(() => fetch('/worked'))"
            )
            .into_bytes(),
            "/hop" => format!(
                "HTTP/1.1 302 Found\r\nLocation: {tracker}/hopped\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .into_bytes(),
            "/fine" | "/script" | "/hopped" => {
                b"HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nConnection: close\r\n\r\nran++".to_vec()
            }
            // A page of the tracker itself, which the user opened.
            "/itself" => page(
                "",
                &format!("<title>itself</title><script>var ran = 0</script><script src='{tracker}/script'></script>"),
            ),
            path => page("", &format!("<title>{path}</title>")),
        }
    });
    *port.lock().unwrap() = server.port;
    const PARTS: [&str; 8] = [
        "/style", "/script", "/hopped", "/image", "/frame", "/fetch", "/nested", "/work",
    ];
    let mut b = Browser::start(id, dir);
    b.engine.navigate(&b.tab, server.url("top.test", "/page"));
    b.wait("the parts that are fine", |_| {
        ["/fine", "/inside", "/hop", "/worked"]
            .iter()
            .all(|path| server.asked_for(path).is_some())
    });
    b.wait("the errors", |b| b.js("String(window.failed)") == text("4"));
    b.settle();
    for path in PARTS {
        assert_eq!(server.asked_for(path), None, "{path}");
    }
    assert_eq!(b.js("String(window.ran)"), text("1"));
    // Its name was not even looked up.
    let asked = b.dns.asked.lock().unwrap().clone();
    assert!(!asked.iter().any(|n| n.contains("hotjar")), "{asked:?}");
    let blocked = b.engine.blocked(&b.tab);
    assert_eq!(blocked.keys().collect::<Vec<_>>(), ["static.hotjar.com"]);
    assert_eq!(blocked["static.hotjar.com"], PARTS.len());

    // A tracker's own site works when the user goes there, and nothing is counted.
    b.engine
        .navigate(&b.tab, server.url("static.hotjar.com", "/itself"));
    b.wait_title("itself");
    b.wait("its own script", |b| {
        b.js("String(window.ran)") == text("1")
    });
    assert!(b.engine.blocked(&b.tab).is_empty());

    // The user allows them on one site, at once and on record.
    let allow = |b: &Browser, change: &dyn Fn(&mut Settings)| {
        let mut settings = b.engine.with_profile(|p| p.settings.clone());
        change(&mut settings);
        b.engine.set_settings(settings).unwrap();
    };
    allow(&b, &|s| s.ads_allowed = vec!["top.test".into()]);
    assert!(
        b.log()
            .contains(&"setting-changed  Ads and trackers allowed on top.test".into())
    );
    server.seen.lock().unwrap().clear();
    b.engine.navigate(&b.tab, server.url("third.test", "/page"));
    b.wait("the errors", |b| {
        b.tab
            .url()
            .is_some_and(|u| u.host_str() == Some("third.test"))
            && b.js("String(window.failed)") == text("4")
    });
    // The page of the tracker itself may still have a request on its way, which was allowed.
    let itself = server.url("static.hotjar.com", "/itself");
    let late = |request: &String| request.contains(&format!("Referer: {itself}\r\n"));
    for path in PARTS {
        let asked = server
            .requests()
            .into_iter()
            .find(|request| request.starts_with(&format!("GET {path} ")) && !late(request));
        assert_eq!(asked, None, "{path}");
    }
    let all_asked = |server: &Server| PARTS.iter().all(|p| server.asked_for(p).is_some());
    b.engine.navigate(&b.tab, server.url("top.test", "/again"));
    b.wait("every part", |_| all_asked(&server));
    assert!(b.engine.blocked(&b.tab).is_empty());

    // Or everywhere.
    allow(&b, &|s| s.block_ads = false);
    assert!(b.log().contains(&"setting-changed  Ad blocker off".into()));
    server.seen.lock().unwrap().clear();
    b.engine
        .navigate(&b.tab, server.url("third.test", "/again"));
    b.wait("every part", |_| all_asked(&server));
}

/// The places that ads leave behind go too, before the page is complete and as long as it is
/// open, also where only a word tells them from the rest.
fn places_of_ads_are_hidden(dir: &Path) {
    let (go, held) = channel::<()>();
    let held = Mutex::new(held);
    let server = Server::start(move |path| {
        if path == "/slow.png" {
            // The page is not complete before this.
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(20));
            return page("", "");
        }
        // A page's rules about styles do not bind the user.
        page(
            "Content-Security-Policy: style-src 'none'\r\n",
            "<title>ready</title><div id=ad class=ad-slot>an ad</div><p id=words>words</p>
            <div id=box class=zox-side-widget>Advertisement</div>
            <div id=news class=zox-side-widget>News, no Advertisement</div>
            <img src=/slow.png><script>
            const add = (id, name) => {
                const late = document.createElement('div');
                late.id = id;
                late.className = name;
                late.textContent = 'late ad';
                document.body.append(late);
            };
            setTimeout(() => add('late', 'ad-banners'), 500);
            // Some pages set all styles again, and ours are among them.
            setTimeout(() => document.adoptedStyleSheets = [], 3000);
            setTimeout(() => add('later', 'ad-wrapper'), 6500);
            </script>",
        )
    });
    let shown = "[window.ad, window.words, window.late, window.later]
        .map(e => e ? e.offsetHeight > 0 : '-').join()";
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("top.test", "/"));
    b.wait("the ads to go", |b| {
        b.js(shown) == text("false,true,false,-")
    });
    assert_eq!(b.js("document.readyState"), text("interactive"));
    go.send(()).unwrap();
    b.wait("the last ad to go", |b| {
        b.js(shown) == text("false,true,false,false")
    });

    let boxes = "[window.box, window.news].map(e => e ? e.offsetHeight > 0 : '-').join()";
    assert_eq!(b.js(boxes), text("true,true"), "a rule for another site");
    b.engine
        .navigate(&b.tab, server.url("cleantechnica.com", "/"));
    b.wait("the box to go", |b| b.js(boxes) == text("false,true"));
    go.send(()).unwrap();

    // Not where the user allows ads.
    let mut settings = b.engine.with_profile(|p| p.settings.clone());
    settings.ads_allowed = vec!["other.test".into()];
    b.engine.set_settings(settings).unwrap();
    b.engine.navigate(&b.tab, server.url("other.test", "/"));
    go.send(()).unwrap();
    b.wait("the late ad", |b| b.js(shown) == text("true,true,true,-"));
    b.settle();
    assert_eq!(b.js(shown), text("true,true,true,-"));
    b.close();
}

/// YouTube sends ads inside its answer about a film. The film stays, they go.
fn ads_are_taken_out_of_films(dir: &Path) {
    const FILM: &str = r#"{"videoDetails":{"title":"a film"},"adPlacements":[{"at":0}],
        "adSlots":[1],"playerAds":[1],"adBreakHeartbeatParams":"x"}"#;
    let answer = |path: &str| match path {
        "/player" => page("", FILM),
        "/next" => page(
            "",
            &format!(r#"[{{"page":"watch"}},{{"playerResponse":{FILM}}}]"#),
        ),
        "/shorts" => page(
            "",
            r#"{"entries":[{"command":{"reelWatchEndpoint":{"videoId":"a"}}},
                {"command":{"reelWatchEndpoint":{"adClientParams":{"isAd":true}}}}]}"#,
        ),
        _ => page(
            "",
            &format!(
                "<title>loading</title><script>var ytInitialPlayerResponse = null;</script>
                <script>var ytInitialPlayerResponse = {FILM};
                const parts = (film) => Object.keys(film).length + film.videoDetails.title;
                (async () => {{
                    const get = async (path) => await fetch(path);
                    window.found = [
                        parts(ytInitialPlayerResponse),
                        parts(await (await get('/player')).json()),
                        parts(JSON.parse(await (await get('/player')).text())),
                        parts((await (await get('/next')).json())[1].playerResponse),
                        (await (await get('/shorts')).json()).entries.length,
                    ].join();
                    document.title = 'ready';
                }})();</script>"
            ),
        ),
    };
    // The engine knows that these names speak TLS only.
    let hosts = [
        "www.youtube.com",
        "m.youtube.com",
        "youtube.com.top.test",
        "notyoutube.com",
    ];
    let config = Arc::new(trusted_tls(dir, &hosts));
    let server = Server::listen(move |stream, seen| {
        let connection = rustls::ServerConnection::new(config.clone()).unwrap();
        let mut tls = rustls::StreamOwned::new(connection, stream);
        let request = read_request(&mut tls);
        if !request.is_empty() {
            let _ = tls.write_all(&answer(request.split(' ').nth(1).unwrap_or_default()));
            seen.lock().unwrap().push(request);
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    let all = text("5a film,5a film,5a film,5a film,2");
    let none = text("1a film,1a film,1a film,1a film,1");
    let mut b = Browser::start("standard", dir);
    let look = |b: &mut Browser, host: &str, expected: &JSValue| {
        let url = format!("https://{host}:{}/watch", server.port);
        b.engine.navigate(&b.tab, Url::parse(&url).unwrap());
        b.wait(host, |b| {
            b.tab.url().is_some_and(|u| u.host_str() == Some(host))
                && b.js("document.title") == text("ready")
        });
        assert_eq!(&b.js("window.found"), expected, "{host}");
    };
    look(&mut b, "www.youtube.com", &none);
    // Other sites keep their own data, whatever they call it.
    look(&mut b, "youtube.com.top.test", &all);
    look(&mut b, "notyoutube.com", &all);

    // The user decides, from the next page on.
    let allow = |b: &Browser, sites: &[&str]| {
        let mut settings = b.engine.with_profile(|p| p.settings.clone());
        settings.ads_allowed = sites.iter().map(|s| (*s).to_owned()).collect();
        b.engine.set_settings(settings).unwrap();
    };
    allow(&b, &["youtube.com"]);
    look(&mut b, "m.youtube.com", &all);
    allow(&b, &[]);
    look(&mut b, "www.youtube.com", &none);
    b.close();
}

/// Pictures and lists are there before the user is, but not all of an endless page (patch 72).
fn pages_load_before_they_are_reached(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>loading</title><style>body { margin: 0; height: 20000px }
            body > * { position: absolute; width: 50px; height: 50px }</style>
            <img loading=lazy src=/near style='top: 2500px'>
            <img loading=lazy src=/far style='top: 8000px'>
            <b id=near style='top: 2500px'></b><b id=far style='top: 8000px'></b><script>
            const saw = window.saw = {};
            const watch = (name, options) => new Promise((done) => {
                const watcher = new IntersectionObserver((entries) => {
                    saw[name] = entries.map((e) => +e.isIntersecting).join('');
                    done(watcher.rootMargin);
                }, options);
                watcher.observe(near);
                watcher.observe(far);
            });
            Promise.all([
                watch('part', { rootMargin: '10%', threshold: 0.01 }),
                watch('list', { rootMargin: '0px 0px 400px 0px' }),
                watch('seen', {}),
                watch('stuck', { rootMargin: '0px 0px 1px 0px' }),
                watch('film', { rootMargin: '300px', threshold: 0.15 }),
            ]).then((margins) => {
                saw.margin = margins[0];
                document.title = 'ready';
            });</script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("top.test", "/"));
    b.wait_title("ready");
    assert_eq!(
        b.js("JSON.stringify(saw)"),
        text(
            r#"{"part":"10","list":"10","seen":"00","stuck":"00","film":"00","margin":"10% 10% 10% 10%"}"#
        )
    );
    b.wait("the picture", |_| server.asked_for("/near").is_some());
    b.settle();
    assert_eq!(server.asked_for("/far"), None);
    b.js("scrollTo(0, 5000); 0");
    b.wait("the next picture", |_| server.asked_for("/far").is_some());
    b.close();
}

fn zoom_of_sites(id: &str, dir: &Path) {
    let server = Server::start(|path| page("", &format!("<title>{path}</title>")));
    let zoom = JSValue::Number;
    let mut b = Browser::start(id, dir);
    b.engine.navigate(&b.tab, server.url("one.test", "/a"));
    b.wait_title("/a");
    b.tab.set_page_zoom(1.5);
    b.engine.keep_zoom(&b.tab);
    b.engine.navigate(&b.tab, server.url("two.test", "/b"));
    b.wait_title("/b");
    assert_eq!(b.js("devicePixelRatio"), zoom(1.0));
    // The usual zoom is not worth remembering.
    for own in [1.2, 1.0] {
        b.tab.set_page_zoom(own);
        b.engine.keep_zoom(&b.tab);
    }
    b.engine.navigate(&b.tab, server.url("www.one.test", "/c"));
    b.wait_title("/c");
    assert_eq!(b.js("devicePixelRatio"), zoom(1.5));
    b.close();
    if id.ends_with('~') {
        return assert!(!dir.join(id).exists(), "the zoom was left behind");
    }

    let kept = Cell::parse(id).unwrap().open(dir).unwrap().kept.zoom;
    assert_eq!(
        kept.into_iter().collect::<Vec<_>>(),
        [("one.test".into(), 150)]
    );
}

/// Newer lists count from the next start. Damaged and older ones never do.
fn block_lists_are_renewed(dir: &Path) {
    let built_in = include_str!("../src/lists/easylist.txt");
    let other = include_str!("../src/lists/easyprivacy.txt");
    let dated = |list: &str, version: &str| {
        let line = list.lines().find(|l| l.starts_with("! Version: "));
        list.replacen(line.unwrap(), &format!("! Version: {version}"), 1)
    };
    // What an earlier window fetched. The second file is only a part of a list.
    let folder = dir.join("lists");
    fs::create_dir(&folder).unwrap();
    let kept = dated(built_in, "209901010000") + "\n||new-ads.test^\n";
    fs::write(folder.join("easylist.txt"), &kept).unwrap();
    let part = "[Adblock Plus 2.0]\n! Version: 209901010000\n";
    fs::write(folder.join("easyprivacy.txt"), part).unwrap();

    let answer = Arc::new(Mutex::new((String::new(), String::new())));
    let answers = answer.clone();
    let server = Server::start(move |path| match path {
        "/easylist.txt" => page("", &answers.lock().unwrap().0),
        "/easyprivacy.txt" => page("", &answers.lock().unwrap().1),
        path => page("", &format!("<title>{path}</title>")),
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("top.test", "/a"));
    b.wait_title("/a");
    b.js(&format!(
        "var ended = ''; for (const host of ['new-ads.test', 'fine.test'])
            fetch('http://' + host + ':{}/' + host, {{mode: 'no-cors'}})
                .then(() => ended += '+', () => ended += '-'); 0",
        server.port
    ));
    b.wait(
        "both requests",
        |b| matches!(b.js("ended"), JSValue::String(t) if t.len() == 2),
    );
    assert!(server.asked_for("/fine.test").is_some());
    assert_eq!(server.asked_for("/new-ads.test"), None);
    // The older of both lists counts, and that is the built-in one instead of the part.
    assert!(aegis::blocker::day() < "2099", "{}", aegis::blocker::day());
    assert_eq!(server.asked_for("/easylist.txt"), None, "nobody asked");

    b.engine.lists = format!("http://127.0.0.1:{}", server.port);
    let mut renew = |first: &str, second: &str| {
        *answer.lock().unwrap() = (first.into(), second.into());
        b.notices.clear();
        b.engine.renew_lists(true);
        b.wait("the lists", |b| !b.notices.is_empty());
        b.notices.remove(0)
    };
    let on_disk = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    for bad in [
        "<html>Sign in</html>",
        &dated(built_in, "202001010000"),
        &dated(built_in, "209901020000")[..9000],
    ] {
        let told = renew(bad, other);
        assert!(told.contains("not used"), "{told}");
        assert_eq!(on_disk("easylist.txt"), kept);
    }
    assert!(aegis::blocker::is_due(&folder));
    let first = dated(built_in, "209901020000");
    let second = dated(other, "209901020000");
    let told = renew(&first, &second);
    assert!(told.starts_with("New block lists"), "{told}");
    assert_eq!(on_disk("easylist.txt"), first);
    assert_eq!(on_disk("easyprivacy.txt"), second);
    assert!(!aegis::blocker::is_due(&folder));
    let told = renew(&first, &second);
    assert!(told.contains("the newest"), "{told}");
    b.close();
}

/// Draws words, a curve and a flat area, and reads them back in each way there is.
const DRAW: &str = "var answer = ''; (async () => {
    const canvas = document.createElement('canvas');
    [canvas.width, canvas.height] = [120, 60];
    const draw = (c) => {
        const g = c.getContext('2d');
        g.fillStyle = 'rgb(255, 0, 0)';
        g.fillRect(0, 0, 120, 60);
        g.fillStyle = 'rgb(10, 20, 30)';
        g.font = '20px Arial';
        g.fillText('Words 123', 5, 25);
        g.arc(90, 40, 14, 0, 7);
        g.fill();
        return g;
    };
    const g = draw(canvas);
    const whole = g.getImageData(0, 0, 120, 60).data;
    const again = g.getImageData(0, 0, 120, 60).data;
    let single = true;
    for (let y = 0; y < 60; y++) for (let x = 0; x < 120; x += 7) {
        const point = g.getImageData(x, y, 1, 1).data;
        for (let c = 0; c < 4; c++) single &&= point[c] === whole[(y * 120 + x) * 4 + c];
    }
    const flat = [...g.getImageData(119, 0, 1, 1).data].join();
    const hash = async (bytes) => {
        let h = 0;
        for (const b of new Uint8Array(bytes)) h = (h * 31 + b) | 0;
        return h;
    };
    const url = canvas.toDataURL();
    const blob = await new Promise((done) => canvas.toBlob(done));
    answer = JSON.stringify({
        same: whole.every((v, i) => v === again[i]) && url === canvas.toDataURL(),
        single, flat,
        prints: [await hash(whole), await hash(new TextEncoder().encode(url)),
            await hash(await blob.arrayBuffer())],
    });
})().catch((e) => answer = String(e)); 0";

fn pages_learn_little_about_the_computer(dir: &Path) {
    let server = Server::start(|path| page("", &format!("<title>{path}</title><p id=p>x</p>")));
    let mut b = Browser::start("standard", dir);
    let mut prints = Vec::new();
    for (host, path) in [("one.test", "/a"), ("two.test", "/b"), ("one.test", "/c")] {
        b.engine.navigate(&b.tab, server.url(host, path));
        b.wait_title(path);
        b.js(DRAW);
        b.wait("the pictures", |b| b.js("answer") != text(""));
        let JSValue::String(answer) = b.js("answer") else {
            panic!("no text")
        };
        let found: serde_json::Value = serde_json::from_str(&answer).expect(&answer);
        // Reading twice, or point by point, brings no news. A flat color stays exact.
        assert_eq!(found["same"], true, "{answer}");
        assert_eq!(found["single"], true, "{answer}");
        assert_eq!(found["flat"], "255,0,0,255", "{answer}");
        prints.push(found["prints"].clone());
    }
    let [one, two, again] = &prints[..] else {
        panic!("three pages")
    };
    for way in 0..3 {
        assert_ne!(one[way], two[way], "two sites, way {way}");
    }
    assert_eq!(one, again, "one site");

    assert_eq!(b.js("navigator.hardwareConcurrency"), JSValue::Number(4.0));
    assert_eq!(
        b.js("[screen.width, screen.height, screen.availWidth, screen.availHeight, outerWidth, outerHeight, screenX, screenY].join()"),
        text("800,600,800,600,800,600,0,0")
    );
    assert_eq!(
        b.js("var exact = 0; for (let i = 0; i < 2000; i++) { const t = performance.now() * 10; if (Math.abs(t - Math.round(t)) > 0.001) exact++ } exact"),
        JSValue::Number(0.0)
    );
    // Fonts that come with other programs look as if they were not there.
    let wide = "(font) => { p.style.cssText = 'display: inline-block; font: 40px ' + font; p.textContent = 'mmmwwwiii123'; return p.offsetWidth }";
    let missing = "['Arial Narrow', 'Bookman Old Style', 'Century Gothic', 'Garamond', 'Meiryo', 'Roboto'].filter(f => width('\"' + f + '\", Consolas') !== width('Consolas')).join()";
    assert_eq!(b.js(&format!("var width = {wide}; {missing}")), text(""));
    assert_eq!(
        b.js("width('Georgia, Consolas') !== width('Consolas')"),
        JSValue::Boolean(true)
    );
    b.close();
}

/// Without a network: the empty tab already has everything that a page could ask.
fn tor_pages_do_not_learn_the_place(dir: &Path) {
    let mut b = Browser::start("research_tor", dir);
    let asked = "[new Date(2026, 6, 1).getTimezoneOffset(), Intl.DateTimeFormat().resolvedOptions().timeZone,
        navigator.language, navigator.languages.join('+'), Intl.DateTimeFormat().resolvedOptions().locale,
        new Date(0).toLocaleDateString()].join('|')";
    let nothing = text("0|UTC|en-US|en-US|en-US|1/1/1970");
    assert_eq!(b.js(asked), nothing);
    // Nor whether Windows is dark. Only the user's own choice counts.
    let dark = "matchMedia('(prefers-color-scheme: dark)').matches";
    for (theme, expected) in [
        (Theme::System, false),
        (Theme::Dark, true),
        (Theme::System, false),
    ] {
        b.engine.with_profile(|p| p.settings.page_theme = theme);
        b.engine.set_system_dark(true);
        b.engine.show_theme(&b.tab);
        b.wait("the theme", |b| b.js(dark) == JSValue::Boolean(expected));
    }
    b.js(&format!(
        "var heard = ''; const code = `postMessage({asked})`;
        new Worker(URL.createObjectURL(new Blob([code]))).onmessage = (e) => heard = e.data; 0"
    ));
    b.wait("the worker", |b| b.js("heard") != text(""));
    assert_eq!(b.js("heard"), nothing);
    b.close();
}

fn lists_open_with_one_click(dir: &Path) {
    let server = Server::start(|path| {
        page(
            "",
            &format!(
                "<title>{path}</title><style>body {{ margin: 0 }}</style><select style='width: 200px; height: 40px'><option>One<option>Two</select>"
            ),
        )
    });
    let mut b = Browser::start("standard", dir);
    for path in ["/a", "/b", "/c"] {
        b.engine.navigate(&b.tab, server.url("one.test", path));
        b.wait_title(path);
        b.wait("the page", |b| b.tab.load_status() == LoadStatus::Complete);
        b.settle();
        b.hidden = 0;
        b.click(50.0, 20.0);
        b.wait("the list", |b| !b.controls.is_empty());
        assert_eq!((b.controls.len(), b.hidden), (1, 0), "{path}");
        b.controls.clear();
    }
    b.close();
}

/// Many sign-ins need it. Only pages that arrive safely, or from this computer, get it.
fn web_cryptography_works(dir: &Path) {
    let server = Server::start(|path| page("", &format!("<title>{path}</title>")));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/here"));
    b.wait_title("/here");
    b.js("var done = ''; (async () => {
        const hex = (b) => Array.from(new Uint8Array(b), (x) => x.toString(16).padStart(2, '0')).join('');
        const words = new TextEncoder().encode('abc');
        const hash = hex(await crypto.subtle.digest('SHA-256', words));
        const how = { name: 'ECDSA', namedCurve: 'P-256', hash: 'SHA-256' };
        const keys = await crypto.subtle.generateKey(how, false, ['sign', 'verify']);
        const signed = await crypto.subtle.sign(how, keys.privateKey, words);
        const good = await crypto.subtle.verify(how, keys.publicKey, signed, words);
        const bad = await crypto.subtle.verify(how, keys.publicKey, signed, new Uint8Array(3));
        done = [hash, good, bad].join();
    })().catch((e) => done = String(e)); 0");
    b.wait("the cryptography", |b| b.js("done") != text(""));
    // The hash of 'abc' that the standard gives as an example.
    let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(b.js("done"), text(&format!("{hash},true,false")));

    b.engine
        .navigate(&b.tab, server.url("plain.test", "/plain"));
    b.wait_title("/plain");
    assert_eq!(b.js("typeof crypto.subtle"), text("undefined"));
    b.close();
}

/// The engine tells of a crash through the delegate. The test does that, because nothing in a
/// page crashes the engine on demand.
fn crashed_pages_are_noticed_and_drawn_again(dir: &Path) {
    let server = Server::start(|path| page("", &format!("<title>{path}</title>")));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("one.test", "/a"));
    b.wait_title("/a");
    assert!(!b.engine.has_crashed(&b.tab));
    let crash = |b: &Browser| {
        let delegate = b.tab.delegate();
        delegate.notify_crashed(b.tab.clone(), "a test".into(), None);
        // The engine then loads its own page for the same address.
        delegate.notify_url_changed(b.tab.clone(), b.tab.url().unwrap());
        delegate.notify_load_status_changed(b.tab.clone(), LoadStatus::Started);
        assert!(b.engine.has_crashed(&b.tab));
    };
    crash(&b);
    b.tab.reload();
    b.wait("the page again", |b| !b.engine.has_crashed(&b.tab));
    b.wait_title("/a");
    crash(&b);
    b.engine.navigate(&b.tab, server.url("one.test", "/b"));
    b.wait_title("/b");
    assert!(!b.engine.has_crashed(&b.tab));

    b.engine.picture(&b.tab);
    b.wait("a picture", |b| !b.pictures.is_empty());
    assert_eq!(b.pictures, [(800, 600)]);
    b.close();
}

/// `SameSite`: what a site gets when another one sends the user there.
fn links_from_other_sites_carry_fewer_cookies(dir: &Path) {
    let server = site_with_cookies(|path, port| match path {
        "/inside" => {
            format!("<title>/inside</title><iframe src='http://evil.test{port}/post'></iframe>")
        }
        "/post" => format!(
            "<form method=post action='http://bank.test{port}/framed'></form><script>document.forms[0].submit()</script>"
        ),
        path => format!("<title>{path}</title>"),
    });
    let mut b = Browser::start("standard", dir);
    let open = |b: &mut Browser, host: &str, path: &str| {
        b.engine.navigate(&b.tab, server.url(host, path));
        b.wait("the page", |b| {
            // Earlier, a script could still run in the page before, or be lost with a page that
            // is only half there.
            b.tab.url() == Some(server.url(host, path))
                && b.tab.page_title().as_deref() == Some(path)
                && b.tab.load_status() == LoadStatus::Complete
        });
    };
    let bank = |path: &str| server.url("bank.test", path);
    let go = |to: Url| format!("location.href = '{to}'; 0");
    let post = |to: Url| {
        format!(
            "const f = document.createElement('form'); f.method = 'post'; f.action = '{to}'; document.body.append(f); f.submit(); 0"
        )
    };
    open(&mut b, "bank.test", "/login");
    let all = "lax none plain strict";
    for (from, script, path, expected) in [
        ("evil.test", go(bank("/link")), "/link", "lax none plain"),
        ("evil.test", post(bank("/form")), "/form", "none"),
        // Link Cleaner redirects to the cleaned address.
        (
            "evil.test",
            go(bank("/cleaned?utm_source=x")),
            "/cleaned",
            "lax none plain",
        ),
        ("bank.test", go(bank("/own-link")), "/own-link", all),
        ("bank.test", post(bank("/own-form")), "/own-form", all),
        (
            "www.bank.test",
            go(bank("/from-own-part")),
            "/from-own-part",
            all,
        ),
    ] {
        open(&mut b, from, "/start");
        b.js(&script);
        b.wait(path, |_| cookies_sent(&server, "bank.test", path).is_some());
        let sent = cookies_sent(&server, "bank.test", path);
        assert_eq!(sent.as_deref(), Some(expected), "{path} from {from}");
        b.wait_title(path);
    }
    open(&mut b, "bank.test", "/typed");
    let typed = cookies_sent(&server, "bank.test", "/typed");
    assert_eq!(typed.as_deref(), Some(all));
    b.engine
        .navigate(&b.tab, bank("/typed-tracked?utm_source=x"));
    b.wait_title("/typed-tracked");
    let typed = cookies_sent(&server, "bank.test", "/typed-tracked");
    assert_eq!(typed.as_deref(), Some(all));
    // Another site's frame must not act as the page around it.
    open(&mut b, "bank.test", "/inside");
    b.wait("the form", |_| {
        cookies_sent(&server, "bank.test", "/framed").is_some()
    });
    let framed = cookies_sent(&server, "bank.test", "/framed");
    assert_eq!(framed.as_deref(), Some("none"));
}

/// Says in its title what an earlier visit left, then leaves the same itself.
const REMEMBERS: &str = "<title>loading</title><script>
    const found = [];
    if (document.cookie.includes('seen')) found.push('cookie');
    if (localStorage.seen) found.push('storage');
    document.cookie = 'seen=1; Max-Age=9999';
    localStorage.seen = 1;
    // Off in this engine. Once on, they need a test here, also of what they leave
    // in the folder for temporary files.
    if (window.indexedDB || window.caches || navigator.serviceWorker) found.push('untested');
    document.title = 'found [' + found.join(' ') + ']';
    </script>";

/// Runs `scenario` again as a process of its own, because the engine starts only
/// once in each, and has it open `url` in the Cell `id`.
fn visit(scenario: &str, dir: &Path, id: &str, url: &Url) -> std::process::ExitStatus {
    Command::new(std::env::current_exe().unwrap())
        .args(["--scenario", scenario])
        .arg(dir)
        .env("AEGIS_TEST_VISIT", format!("{url} {id}"))
        .status()
        .unwrap()
}

fn nothing_crosses_cells(dir: &Path) {
    if let Ok(visit) = std::env::var("AEGIS_TEST_VISIT") {
        let (url, id) = visit.split_once(' ').unwrap();
        let expected = Url::parse(url).unwrap().query().unwrap().replace('+', " ");
        let mut b = Browser::start(id, dir);
        b.engine.navigate(&b.tab, Url::parse(url).unwrap());
        b.wait_title(&format!("found [{expected}]"));
        b.close();
        return;
    }
    let server = Server::start(|_| page("", REMEMBERS));
    let all = "cookie+storage";
    for (id, found) in [
        ("standard+Work", ""),
        ("standard+Work", all),
        ("standard+Shop", ""),
        ("standard", ""),
        ("standard", all),
        ("standard~", ""),
        ("guarded+Work", ""),
        ("banking", ""),
        ("standard+Work", all),
    ] {
        let url = server.url("127.0.0.1", &format!("/?{found}"));
        let status = visit("nothing_crosses_cells", dir, id, &url);
        assert!(status.success(), "{id} should have found '{found}'");
    }
    // The engine keeps cookies in memory until it closes, so ask the server too.
    for (path, cookie) in [("/?", false), (&format!("/?{all}"), true)] {
        let asked = server.asked_for(path).unwrap().to_lowercase();
        assert_eq!(asked.contains("cookie: seen=1"), cookie, "{path}");
    }
}

fn disposable_cells_leave_nothing(dir: &Path) {
    // Where the engine would put its files by itself.
    let outside = dir.join("outside");
    if let Ok(visit) = std::env::var("AEGIS_TEST_VISIT") {
        let (url, id) = visit.split_once(' ').unwrap();
        // SAFETY: always sound on Windows.
        unsafe { std::env::set_var("TMP", &outside) };
        let mut b = Browser::start(id, dir);
        b.engine.navigate(&b.tab, Url::parse(url).unwrap());
        b.wait_title("found []");
        b.engine.record("test", "");
        assert!(b.log().iter().all(|entry| !entry.contains("127.0.0.1")));
        if url.ends_with("crash") {
            std::process::exit(3);
        }
        b.close();
        return;
    }
    fs::create_dir(&outside).unwrap();
    let server = Server::start(|_| page("", REMEMBERS));
    let id = "standard~0123456789abcdef";
    let run = |path| {
        let url = server.url("127.0.0.1", path);
        visit("disposable_cells_leave_nothing", dir, id, &url).code()
    };
    assert_eq!(run("/"), Some(0));
    assert!(!dir.join(id).exists(), "the folder is still there");
    assert_eq!(run("/crash"), Some(3));
    assert!(dir.join(id).exists(), "the crash left nothing to test with");
    forgets(&dir.join(id), "127.0.0.1");
    cell::remove_leftovers(dir);
    assert!(!dir.join(id).exists(), "the crash left the folder");
    // The engine leaves an empty database here.
    forgets(&outside, "127.0.0.1");
}

fn cell(id: &str) -> Cell {
    Cell::parse(id).unwrap()
}

/// Asks the window of `dir` to open `url`, as Standard would, while `b` runs.
fn send_while_running(b: &mut Browser, dir: &Path, url: &Url) -> Outcome {
    let (dir, url) = (dir.to_owned(), url.clone());
    let to = b.engine.cell().clone();
    let sending = thread::spawn(move || handoff::send(&dir, &cell("standard"), &to, &url, None));
    b.wait("the sender", |_| sending.is_finished());
    sending.join().unwrap()
}

/// Standard and Guarded as two processes, as when the user runs them.
fn handoff_between_two_windows(dir: &Path) {
    let stop = dir.join("stop");
    if std::env::var_os("AEGIS_TEST_RECEIVER").is_some() {
        let mut b = Browser::start("guarded", dir);
        b.wait("the end of the test", |_| stop.exists());
        assert_eq!(b.received.len(), 1);
        assert_eq!(
            b.log(),
            [
                "window-opened  guarded",
                "handoff-received plain.test standard"
            ]
        );
        b.close();
        return;
    }
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start("standard", dir);
    let url = server.url("plain.test", "/private?token=SECRET");
    b.engine.hand_off(cell("guarded"), url.clone(), None);
    b.wait("the first answer", |b| !b.outcomes.is_empty());
    assert!(matches!(b.outcomes.remove(0), Outcome::NotSent(_)));

    let mut receiver = Command::new(std::env::current_exe().unwrap())
        .args(["--scenario", "handoff_between_two_windows"])
        .arg(dir)
        .env("AEGIS_TEST_RECEIVER", "1")
        .spawn()
        .unwrap();
    let mut tries = 0;
    loop {
        b.engine.hand_off(cell("guarded"), url.clone(), None);
        b.wait("the answer", |b| !b.outcomes.is_empty());
        tries += 1;
        match b.outcomes.remove(0) {
            Outcome::Accepted => break,
            Outcome::NotSent(why) if tries < 5 => eprintln!("not up yet: {why}"),
            other => panic!("{other:?}"),
        }
    }
    b.wait("Guarded's connection", |_| !server.requests().is_empty());
    b.settle();
    // Guarded turned the address into HTTPS, and Standard did not load it.
    assert!(server.requests().iter().all(|r| r == "TLS"));
    assert_eq!(b.tab.url().unwrap().as_str(), "about:blank");
    fs::write(&stop, "").unwrap();
    assert!(receiver.wait().unwrap().success());

    let log = b.log();
    assert_eq!(
        &log[..3],
        [
            "window-opened  standard",
            "handoff-started plain.test guarded",
            "handoff-not-sent plain.test guarded"
        ]
    );
    assert_eq!(log.last().unwrap(), "handoff-accepted plain.test guarded");
    for preset in ["standard", "guarded"] {
        let text = fs::read_to_string(dir.join(preset).join("audit.jsonl")).unwrap();
        assert!(text.contains("plain.test"));
        assert!(!text.contains("SECRET") && !text.contains("private"));
    }
}

fn is_listening(profile: &Path) -> bool {
    let name = handoff::pipe_name(profile).unwrap();
    let name = name.rsplit('\\').next().unwrap();
    fs::read_dir(r"\\.\pipe\")
        .unwrap()
        .flatten()
        .any(|pipe| pipe.file_name() == name)
}

fn handoff_never_reaches_banking(dir: &Path) {
    if std::env::var_os("AEGIS_TEST_CONTROL").is_some() {
        let _b = Browser::start("guarded", dir);
        assert!(
            is_listening(&dir.join("guarded")),
            "the check does not work"
        );
        return;
    }
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start("banking", dir);
    assert!(!is_listening(&dir.join("banking")));
    let url = server.url("plain.test", "/");
    assert_eq!(
        send_while_running(&mut b, &dir.join("banking"), &url),
        Outcome::Refused(Refusal::Banking)
    );
    for (to, why) in [
        ("guarded", Refusal::Direction),
        ("standard", Refusal::Direction),
        ("banking", Refusal::Banking),
    ] {
        b.engine.hand_off(cell(to), url.clone(), None);
        b.wait("the answer", |b| !b.outcomes.is_empty());
        assert_eq!(b.outcomes.remove(0), Outcome::Refused(why));
    }
    b.settle();
    assert!(b.received.is_empty() && server.requests().is_empty());
    assert_eq!(
        b.log().last().unwrap(),
        "handoff-refused plain.test banking: banking"
    );
    let control = Command::new(std::env::current_exe().unwrap())
        .args(["--scenario", "handoff_never_reaches_banking"])
        .arg(dir)
        .env("AEGIS_TEST_CONTROL", "1")
        .status()
        .unwrap();
    assert!(control.success());
}

fn frame(body: &str) -> Vec<u8> {
    [&(body.len() as u32).to_be_bytes(), body.as_bytes()].concat()
}

fn handoff_refuses_hostile_input(dir: &Path) {
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start("guarded", dir);
    let profile = dir.join("guarded");
    let name = handoff::pipe_name(&profile).unwrap();
    let url = server.url("plain.test", "/");
    let open = |from: &str, to: &str, url: &str| {
        frame(&format!(
            r#"{{"v":2,"type":"open","from":"{from}","to":"{to}","url":"{url}"}}"#
        ))
    };

    // Another program sends a perfect request, and hears nothing back.
    let good = open("standard", "guarded", url.as_str());
    let bytes: Vec<String> = good.iter().map(u8::to_string).collect();
    let script = format!(
        "$p = New-Object IO.Pipes.NamedPipeClientStream('.', '{}', 'InOut'); $p.Connect(5000); \
         try {{ $b = [byte[]]({}); $p.Write($b, 0, $b.Length); if ($p.ReadByte() -ge 0) {{ exit 3 }} }} \
         catch [IO.IOException] {{ }}; exit 7",
        name.rsplit('\\').next().unwrap(),
        bytes.join(",")
    );
    let mut other = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .spawn()
        .unwrap();
    b.wait("the other program", |_| other.try_wait().unwrap().is_some());
    assert_eq!(other.wait().unwrap().code(), Some(7));

    // Aegis itself, taken over, sends rubbish and forbidden requests.
    let refused = |reason: &str| Some(format!(r#""reason":"{reason}""#));
    for (bytes, answer) in [
        (vec![0; 4], None),
        (vec![0xff; 32], None),
        (65_537u32.to_be_bytes().to_vec(), None),
        (frame("not json"), None),
        (frame(r#"{"v":1,"type":"open"}"#), None),
        (frame(r#"{"v":2,"type":"shutdown"}"#), None),
        (
            open("standard", "guarded", "http://127.0.0.1/"),
            refused("private-address"),
        ),
        (
            open("standard", "guarded", "file:///C:/"),
            refused("scheme"),
        ),
        (
            open("guarded", "guarded", url.as_str()),
            refused("direction"),
        ),
        (
            open("standard", "banking", url.as_str()),
            refused("wrong-window"),
        ),
    ] {
        let name = name.clone();
        let sent = bytes.clone();
        let client = thread::spawn(move || {
            let mut pipe = loop {
                match fs::OpenOptions::new().read(true).write(true).open(&name) {
                    Ok(pipe) => break pipe,
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            };
            let _ = pipe.write_all(&sent);
            let mut reply = Vec::new();
            let _ = pipe.read_to_end(&mut reply);
            String::from_utf8_lossy(&reply).into_owned()
        });
        b.wait("the client", |_| client.is_finished());
        let reply = client.join().unwrap();
        match answer {
            Some(reason) => assert!(reply.contains(&reason), "{reply}"),
            None => assert_eq!(reply, "", "{bytes:?}"),
        }
    }
    b.settle();
    assert!(b.received.is_empty() && server.requests().is_empty());
    // It still works for a proper request afterwards.
    assert_eq!(
        send_while_running(&mut b, &profile, &url),
        Outcome::Accepted
    );
    b.wait("the connection", |_| !server.requests().is_empty());
}

fn handoff_needs_the_audit_log(dir: &Path) {
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start("guarded", dir);
    let profile = dir.join("guarded");
    let mut log = fs::OpenOptions::new()
        .append(true)
        .open(profile.join("audit.jsonl"))
        .unwrap();
    log.write_all(b"{}\n").unwrap();
    let url = server.url("plain.test", "/");
    // The receiver cannot record it, so it opens nothing.
    assert_eq!(
        send_while_running(&mut b, &profile, &url),
        Outcome::Refused(Refusal::Unavailable)
    );
    b.settle();
    assert!(b.received.is_empty() && server.requests().is_empty());
    assert!(b.notices.iter().any(|n| n.contains("audit log")));
}

fn audit_log_records_blocks(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>links</title><a id=a href='evil:run?token=SECRET'>x</a>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("links");
    b.js("document.getElementById('a').click()");
    b.wait("the block", |b| !b.notices.is_empty());
    assert_eq!(
        b.log(),
        ["window-opened  standard", "link-blocked plain.test evil"]
    );
    for _ in 0..60 {
        b.js("document.getElementById('a').click()");
    }
    b.wait("every block", |b| b.notices.len() == 61);
    let log = b.log();
    // Two minutes at most were touched, each with its own limit.
    assert!(log.len() <= 1 + 2 * 21, "{}", log.len());
    assert!(log.iter().any(|l| l.starts_with("entries-skipped")));
    b.close();
}

// ---- Link Guard and Trust Ledger ----

fn link_guard_stops(preset: &str, dir: &Path) {
    let server = Server::start(|_| page("", "<title>bad</title>"));
    let mut b = Browser::start(preset, dir);
    let name = "paypal.com.login.test";
    b.engine
        .navigate(&b.tab, server.url(name, "/x?token=SECRET"));
    let (warning, rules) = b.warning();
    assert!(rules.contains(&"brand.address-inside"), "{rules:?}");
    assert!(!warning.open);
    b.settle();
    // Not even the name was looked up.
    assert!(server.requests().is_empty());
    assert!(!b.dns.asked.lock().unwrap().iter().any(|n| n == name));
    assert_eq!(b.tab.url().unwrap().as_str(), "about:blank");
    let log = b.log();
    assert!(
        log[1].starts_with("link-guard-stopped login.test "),
        "{log:?}"
    );
    assert!(!log[1].contains("SECRET"));

    assert!(b.engine.proceed(&warning));
    b.wait("the page's server", |_| !server.requests().is_empty());
    assert!(b.warnings.is_empty());
    assert!(
        b.log()
            .iter()
            .any(|l| l.starts_with("link-guard-continued login.test "))
    );
}

/// Links, redirects, new tabs, and links whose text lies. The page that led
/// there stays open and working.
fn link_guard_follows_every_way_in(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>start</title><a id=a>go</a><a id=lie>www.paypal.com</a>",
        )
    });
    let port = server.port;
    let there = Server::start(move |path| {
        match path {
        "/redirect" => format!(
            "HTTP/1.1 302 Found\r\nLocation: http://paypal-login.test:{port}/end?redirect\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes(),
        _ => page("", "<title>there</title>"),
    }
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    // While the engine still finishes with an address that was stopped, it ignores the next one,
    // and nothing says when that is over. So the page tries again, as people do.
    let again = |b: &mut Browser, what: &str, script: &str, done: &dyn Fn(&Browser) -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(b) {
            assert!(Instant::now() < end, "{what} was not stopped");
            b.js(script);
            let soon = Instant::now() + Duration::from_secs(3);
            while !done(b) && Instant::now() < soon {
                b.turn();
            }
        }
    };
    // Each has an address of its own, so a late warning is not taken for the next one.
    let stopped = |b: &mut Browser, how: &str, script: &str, url: &Url| {
        again(b, how, script, &|b| {
            b.warnings.iter().any(|w| w.url == *url)
        });
        b.warnings.retain(|w| w.url == *url);
        b.warning()
    };
    let redirect = there.url("other.test", "/redirect");
    for (how, script) in [
        ("link", "a.href = 'BAD'; a.click(); 0".to_owned()),
        ("script", "location.href = 'BAD'; 0".into()),
        ("redirect", format!("location.href = '{redirect}'; 0")),
        ("tab", "window.open('BAD'); 0".into()),
    ] {
        let bad = server.url("paypal-login.test", &format!("/end?{how}"));
        let (_, rules) = stopped(&mut b, how, &script.replace("BAD", bad.as_str()), &bad);
        assert!(rules.contains(&"brand.account-words"), "{how}: {rules:?}");
        assert_eq!(b.js("document.title"), text("start"), "{how}");
    }
    assert!(there.asked_for("/redirect").is_some());
    // The text of this link names a famous site. With the missing encryption that is enough.
    let lie = there.url("other.test", "/lie");
    b.js("window.before = 1; 0");
    b.tab.reload();
    b.wait("the page to be new", |b| {
        b.js("window.before === undefined && document.title === 'start'") == JSValue::Boolean(true)
    });
    b.settle();
    b.js(&format!("lie.href = '{lie}'; 0"));
    // Aegis looks at the links again when a password field gets the keyboard.
    b.warnings.clear();
    b.js("const p = document.createElement('input'); p.type = 'password'; document.body.append(p); p.focus(); 0");
    let (warning, _) = b.warning();
    assert!(warning.open);
    b.settle();
    let (_, rules) = stopped(&mut b, "a link that lies", "lie.click(); 0", &lie);
    assert!(rules.contains(&"link.text-differs"), "{rules:?}");
    // Written into the link: refused without a question.
    let data = "location.href = 'data:text/html,<title>inside</title>'; 0";
    again(&mut b, "a page inside a link", data, &|b| {
        b.notices
            .iter()
            .any(|n| n.contains("written into the link"))
    });
    b.settle();
    assert_eq!(b.js("document.title"), text("start"));
    assert!(!server.requests().iter().any(|r| r.contains("/end")));
    assert!(there.asked_for("/lie").is_none());
}

/// A server for pages that speaks HTTP/2, and counts its connections.
struct Http2 {
    port: u16,
    connections: Arc<AtomicUsize>,
    hang_up: Arc<tokio::sync::Notify>,
}

fn serve_http2(mut tls: rustls::ServerConfig) -> Http2 {
    tls.alpn_protocols = vec![b"h2".to_vec()];
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = Http2 {
        port: listener.local_addr().unwrap().port(),
        connections: Arc::default(),
        hang_up: Arc::default(),
    };
    let (connections, hang_up) = (server.connections.clone(), server.hang_up.clone());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    thread::spawn(move || {
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                connections.fetch_add(1, Ordering::Relaxed);
                let (tls, hang_up) = (tls.clone(), hang_up.clone());
                tokio::spawn(async move {
                    // As if it were far away, so that everybody asks before the first one is through.
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    let Ok(stream) = tls.accept(stream).await else {
                        return;
                    };
                    let service = hyper::service::service_fn(|_| async {
                        let page = Full::new(Bytes::from("<title>ready</title>"));
                        let answer = http::Response::builder().header("content-type", "text/html");
                        answer.header("cache-control", "no-store").body(page)
                    });
                    let connection = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                        .serve_connection(TokioIo::new(stream), service);
                    let mut connection = std::pin::pin!(connection);
                    tokio::select! {
                        _ = connection.as_mut() => {}
                        () = hang_up.notified() => {
                            connection.as_mut().graceful_shutdown();
                            let _ = connection.await;
                        }
                    }
                });
            }
        });
    });
    server
}

/// Patch 70: forty files at once share a connection, if the server can do that.
fn one_connection_carries_a_page(dir: &Path) {
    let tls = trusted_tls(dir, &["two.test", "one.test"]);
    let two = serve_http2(tls.clone());
    // This one speaks HTTP/1.1, and hangs up after each answer.
    let config = Arc::new(tls);
    let one = Server::listen(move |stream, seen| {
        let connection = rustls::ServerConnection::new(config.clone()).unwrap();
        let mut tls = rustls::StreamOwned::new(connection, stream);
        let request = read_request(&mut tls);
        if !request.is_empty() {
            seen.lock().unwrap().push(request);
            let _ = tls.write_all(&page("Cache-Control: no-store\r\n", "<title>ready</title>"));
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    let connections = || two.connections.load(Ordering::Relaxed);
    let mut b = Browser::start("standard", dir);
    let ask = |b: &mut Browser, port: u16, name: &str| {
        b.js(&format!(
            "window.came = window.failed = 0;
            for (let i = 0; i < 40; i++)
                fetch(`https://{name}:{port}/${{i}}`, {{mode: 'no-cors'}}).then(() => came++, () => failed++); 0"
        ));
        b.wait("forty answers", |b| {
            b.js("came + failed") == JSValue::Number(40.0)
        });
        b.js("came")
    };
    let all = JSValue::Number(40.0);

    let address = format!("https://two.test:{}/", two.port);
    b.engine.navigate(&b.tab, Url::parse(&address).unwrap());
    b.wait_title("ready");
    assert_eq!(ask(&mut b, two.port, "two.test"), all);
    assert_eq!(connections(), 1);
    // The server ends the connection. Of the next forty, the first four may open one.
    two.hang_up.notify_waiters();
    b.settle();
    assert_eq!(ask(&mut b, two.port, "two.test"), all);
    let now = connections();
    assert!((2..=5).contains(&now), "{now}");
    // A port where nobody answers. They do not fail one after the other.
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = nobody.local_addr().unwrap().port();
    drop(nobody);
    assert_eq!(ask(&mut b, port, "two.test"), JSValue::Number(0.0));

    // Nobody knows yet that this server speaks only HTTP/1.1.
    assert_eq!(ask(&mut b, one.port, "one.test"), all);
    assert_eq!(connections(), now);
}

/// Every way from a site of the internet to this computer or its network. The user is asked once.
fn sites_do_not_reach_the_network(dir: &Path) {
    let near = Server::start(|path| {
        page(
            "Access-Control-Allow-Origin: *\r\n",
            &format!("<title>near {path}</title>"),
        )
    });
    let port = near.port;
    let far = Server::start_at(INTERNET, move |path| {
        match path {
        "/go" => format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/redirect\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
        "/worker.js" => b"HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nConnection: close\r\n\r\nonmessage = e => fetch(e.data).then(() => postMessage('reached'), () => postMessage('refused'))".to_vec(),
        "/guest" => page("", &format!("<meta name=referrer content=no-referrer><script>
            fetch('http://127.0.0.1:{port}/guest', {{mode: 'no-cors'}}).catch(() => 0).then(() => fetch('/told'));
            </script>")),
        "/empty" => page("", "empty"),
        "/leaves" => page("", &format!("<script>location.href = 'http://127.0.0.1:{port}/left'</script>")),
        "/refreshes" => page("", &format!("<meta http-equiv=refresh content='0; url=http://127.0.0.1:{port}/refreshed'>")),
        // The page hides who it is as well as a page can.
        _ => page("Access-Control-Allow-Origin: *\r\n", "<title>far</title><meta name=referrer content=no-referrer><script>
            const image = url => new Promise(done => { const i = new Image(); i.onload = i.onerror = () => done(); i.src = url; });
            const frame = (url, more) => new Promise(done => { const f = document.createElement('iframe'); Object.assign(f, more); if (url) f.src = url; f.onload = () => done(); document.documentElement.append(f); setTimeout(done, 3000); });
            const work = url => new Promise(done => { const w = new Worker('/worker.js'); w.onmessage = e => done(e.data); w.postMessage(url); });
            const socket = url => new Promise(done => { const s = new WebSocket(url); s.onopen = s.onerror = s.onclose = () => done(); });
            </script><form method=post><input name=order value=restart></form>"),
    }
    });
    let mut b = Browser::start("standard", dir);
    let site = far.url("site.far.test", "/");
    let visit = |b: &mut Browser| {
        b.engine.navigate(&b.tab, site.clone());
        b.wait_title("far");
        b.wait("the page to be idle", |b| !b.engine.is_loading(&b.tab));
    };
    let tries = |b: &mut Browser| {
        let script = "window.done = 0; (async () => {
            for (const host of ['127.0.0.1', 'nas.test', 'localhost', '[::ffff:7f00:1]', '2130706433']) {
                await fetch(`http://${host}:PORT/fetch`).catch(() => 0);
                await fetch(`http://${host}:PORT/order`, {method: 'POST', mode: 'no-cors', body: 'x'}).catch(() => 0);
            }
            await fetch('/go').catch(() => 0);
            await image('http://nas.test:PORT/image');
            await frame('http://127.0.0.1:PORT/frame');
            await frame('', {sandbox: 'allow-scripts', srcdoc: `<script>fetch('http://127.0.0.1:PORT/hidden', {mode: 'no-cors'})</` + `script>`});
            // Frames that go there later: moved by the page, by themselves, by a link and by a form.
            const near = 'http://127.0.0.1:PORT', wait = () => new Promise(done => setTimeout(done, 300));
            await frame('/empty', {name: 'moved'});
            const moved = document.querySelector('[name=moved]');
            moved.contentWindow.location = near + '/moved'; await wait();
            moved.src = near + '/source'; await wait();
            const link = Object.assign(document.createElement('a'), {href: near + '/linked', target: 'moved'});
            document.body.append(link); link.click(); await wait();
            const form = Object.assign(document.createElement('form'), {action: near + '/formed', target: 'moved'});
            document.body.append(form); form.submit(); await wait();
            await frame('/leaves'); await wait();
            await frame('/refreshes'); await wait();
            await work('http://127.0.0.1:PORT/worker');
            await socket('ws://127.0.0.1:PORT/socket');
            window.done = 1;
        })(); 0";
        b.js(&script.replace("PORT", &port.to_string()));
        b.wait("all tries", |b| b.js("window.done") == JSValue::Number(1.0));
        b.settle();
    };
    visit(&mut b);
    tries(&mut b);
    assert_eq!(near.requests(), [] as [&str; 0]);
    let asked = [("far.test".to_owned(), "127.0.0.1".to_owned())];
    assert_eq!(b.near, asked, "asked once");
    let refused = "network-refused far.test 127.0.0.1".to_owned();
    assert!(b.log().contains(&refused), "{:?}", b.log());
    // A form gives orders, so not even the user's click sends it there. The page stays.
    b.js(&format!(
        "document.forms[0].action = 'http://127.0.0.1:{port}/form'; document.forms[0].submit(); 0"
    ));
    b.settle();
    assert_eq!(b.js("document.title"), text("far"));
    assert_eq!(near.requests(), [] as [&str; 0]);

    // The way back is open, and the network can use itself. A link leads there as well.
    b.js(&format!("location.href = 'http://nas.test:{port}/link'; 0"));
    b.wait_title("near /link");
    b.wait("the page to be idle", |b| !b.engine.is_loading(&b.tab));
    let reach = |b: &mut Browser, url: &str| {
        b.js(&format!(
            "window.came = 0; fetch('{url}').then(() => came = 1, () => came = 2); 0"
        ));
        b.wait("an answer", |b| b.js("came") != JSValue::Number(0.0));
        b.js("came") == JSValue::Number(1.0)
    };
    assert!(reach(&mut b, &format!("http://127.0.0.1:{port}/own")));
    assert!(reach(&mut b, far.url("site.far.test", "/data").as_str()));

    // But not a site of the internet that is a guest in one of its pages.
    let guest = far.url("guest.far.test", "/guest");
    b.js(&format!(
        "const f = document.createElement('iframe'); f.src = '{guest}'; document.body.append(f); 0"
    ));
    b.wait("the guest", |_| far.asked_for("/told").is_some());
    assert!(near.asked_for("/guest").is_none());

    // The user allowed the site.
    let mut settings = b.engine.with_profile(|p| p.settings.clone());
    settings.near_allowed = vec!["far.test".into()];
    b.engine.set_settings(settings).unwrap();
    visit(&mut b);
    tries(&mut b);
    for path in [
        "/fetch",
        "/redirect",
        "/image",
        "/frame",
        "/worker",
        "/socket",
    ] {
        assert!(near.asked_for(path).is_some(), "{path}");
    }
    assert_eq!(b.near.len(), 1, "allowed, so nothing to ask");
    let changed = "setting-changed  Your network allowed on far.test";
    assert!(b.log().iter().any(|l| l == changed), "{:?}", b.log());
}

/// What an audit found: ways around the rule above that are not a plain request.
fn no_detour_leads_into_the_network(dir: &Path) {
    let near = Server::start(|path| page("", &format!("<title>near {path}</title>")));
    let port = near.port;
    let far = Server::start_at(INTERNET, move |path| {
        match path {
        "/file.pdf" => format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/reboot\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
        _ => page("", "<title>far</title>"),
    }
    });
    let mut gaps = Vec::new();
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, far.url("site.far.test", "/"));
    b.wait_title("far");
    b.wait("the page to be idle", |b| !b.engine.is_loading(&b.tab));

    // While nobody knows where a name leads, nothing goes there. The relay would say so.
    b.dns.broken.store(true, Ordering::Relaxed);
    b.js("window.late = 0; fetch('http://late.test/', {method: 'POST', mode: 'no-cors'}).catch(() => late = 1); 0");
    b.wait("the refusal", |b| b.js("late") == JSValue::Number(1.0));
    b.settle();
    if b.log().iter().any(|l| l.starts_with("network-failed")) {
        gaps.push("a name without an answer".to_owned());
    }
    b.dns.broken.store(false, Ordering::Relaxed);

    // The user agreed to a file of the internet, not to an order for the router.
    let file = far.url("site.far.test", "/file.pdf");
    b.engine.download(file, dir.join("downloads"));
    b.wait("the download", |b| !b.downloaded.is_empty());
    match b.downloaded.remove(0) {
        Err(e) if e.contains("your own network") => {}
        other => gaps.push(format!("a download: {other:?}")),
    }

    // A worker without an origin goes on when the user leaves its page for a device.
    b.js(&format!(
        "const order = `setInterval(() => fetch('http://nas.test:{port}/order', {{method: 'POST', mode: 'no-cors', body: 'x'}}).catch(() => 0), 100)`;
        window.worker = new Worker('data:text/javascript,' + encodeURIComponent(order)); 0"
    ));
    b.settle();
    b.js(&format!(
        "location.href = 'http://nas.test:{port}/device'; 0"
    ));
    b.wait_title("near /device");
    b.settle();
    let orders = near.requests().into_iter();
    gaps.extend(orders.filter(|r| r.starts_with("POST")).take(1));

    // A page can make up any number of names. Those above the limit are refused at once, while
    // the first ones still wait for the DNS server.
    b.js("window.first = -1; for (let n = 0; n < 600; n++)
        fetch(`http://n${n}.slow.test/`).catch(() => { if (first < 0) first = n; }); 0");
    b.wait("a refusal", |b| b.js("first") != JSValue::Number(-1.0));
    let first = b.js("first");
    if !matches!(first, JSValue::Number(n) if n > 200.0) {
        gaps.push(format!("too many names: {first:?}"));
    }
    assert!(gaps.is_empty(), "{gaps:#?}");
}

/// A yes works in every kind of tab, also when the stopped page was its first.
fn link_guard_lets_the_user_go_on(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>start</title><a id=a target=_blank rel=noopener>go</a>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    let go_on = |b: &mut Browser, name: &str, start: &dyn Fn(&mut Browser, &Url)| {
        let url = server.url(name, &format!("/{name}"));
        start(b, &url);
        let (warning, _) = b.warning();
        assert_eq!(warning.url, url);
        b.settle();
        assert!(server.asked_for(url.path()).is_none(), "{name}");
        assert!(b.engine.proceed(&warning));
        b.wait(name, |_| {
            warning.webview.url().as_ref() == Some(&url)
                && warning.webview.page_title().as_deref() == Some("start")
        });
    };
    go_on(&mut b, "paypal-login.test", &|b, url| {
        b.js(&format!("window.open('{url}'); 0"));
    });
    go_on(&mut b, "paypal-help.test", &|b, url| {
        b.js(&format!("a.href = '{url}'; a.click(); 0"));
    });
    go_on(&mut b, "paypal-secure.test", &|b, url| {
        let tab = b.engine.open(url.clone(), 1.0);
        b.received.push(tab);
    });
    assert_eq!(b.opened.len(), 2);
}

fn link_guard_leaves_ordinary_pages(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>shop</title>Act now! <input id=name><input id=pin type=password>",
        )
    });
    let mut b = Browser::start("standard", dir);
    // On this computer nothing is checked, not even a password.
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("shop");
    b.js("pin.focus(); 0");
    b.settle();
    assert!(b.engine.signs(&b.tab).is_empty());
    // Elsewhere there are signs, but none of them stops the page.
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait("the wording", |b| {
        b.engine
            .signs(&b.tab)
            .iter()
            .any(|s| s.rule == "page.scam-wording")
    });
    b.js("document.getElementById('name').focus(); 0");
    b.settle();
    assert!(b.warnings.is_empty());
    assert!(b.engine.with_profile(|p| p.ledger.sites.is_empty()));
}

fn passwords_are_watched(dir: &Path) {
    let server = Server::start(|_| page("", "<title>sign in</title><input id=pin type=password>"));
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("sign in");
    b.js("pin.focus(); 0");
    let (warning, rules) = b.warning();
    assert!(warning.open && warning.level == Level::Block);
    assert!(rules.contains(&"password.unencrypted"), "{rules:?}");
    assert!(b.engine.with_profile(|p| p.ledger.is_raised("plain.test")));
    assert!(
        b.log()
            .iter()
            .any(|l| l.starts_with("site-raised plain.test "))
    );

    // The raised site now needs a yes, though one sign did not stop it before.
    b.engine
        .navigate(&b.tab, server.url("plain.test", "/again"));
    let (warning, rules) = b.warning();
    assert!(!warning.open);
    assert_eq!(rules, ["address.unencrypted", "address.port"]);
    b.settle();
    // The first page's icon may arrive late; nothing else was asked for.
    for request in server.requests() {
        assert!(
            request.starts_with("GET / ") || request.starts_with("GET /favicon.ico "),
            "{request}"
        );
    }
    // Other sites are not affected.
    b.engine.navigate(&b.tab, server.url("other.test", "/"));
    b.wait("the other site", |b| {
        b.tab
            .url()
            .is_some_and(|u| u.host_str() == Some("other.test"))
    });
    // Only the user lowers it, and that works at once.
    b.engine.change_trust("plain.test", Change::Lower).unwrap();
    b.engine
        .navigate(&b.tab, server.url("plain.test", "/lowered"));
    b.wait("the lowered site", |_| {
        server.asked_for("/lowered").is_some()
    });
    assert!(b.warnings.is_empty());
    assert!(b.log().contains(&"site-lowered plain.test ".into()));
}

/// Looking around on a site first, or an earlier yes to something else, does not
/// answer the question about a password. One yes does, and only for that site.
fn the_first_password_is_always_asked_about(dir: &Path) {
    let server = Server::start(|path| match path {
        "/" => page("", "<title>front</title>Computer is infected! Act now!"),
        _ => page("", "<title>sign in</title><input id=pin type=password>"),
    });
    let mut b = Browser::start("standard", dir);
    let ask = |b: &mut Browser, host: &str, path: &str| {
        let url = server.url(host, path);
        b.engine.navigate(&b.tab, url.clone());
        b.wait("the page", |b| {
            b.tab.url().as_ref() == Some(&url) && b.tab.page_title().as_deref() == Some("sign in")
        });
        b.js("pin.focus(); 0");
        let (warning, rules) = b.warning();
        assert!(
            warning.open && rules.contains(&"password.first-here"),
            "{rules:?}"
        );
        warning
    };
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    let (wording, rules) = b.warning();
    assert!(rules.contains(&"page.scam-wording"), "{rules:?}");
    assert!(b.engine.proceed(&wording));
    b.engine.change_trust("plain.test", Change::Lower).unwrap();

    ask(&mut b, "plain.test", "/one");
    // Without a yes the next page asks again. The first one raised the site, for
    // its missing encryption, so it is lowered to get there.
    b.engine.change_trust("plain.test", Change::Lower).unwrap();
    let again = ask(&mut b, "plain.test", "/two");
    assert!(b.engine.proceed(&again));
    let first_here = |b: &Browser| {
        let signs = b.engine.signs(&b.tab);
        signs.iter().any(|s| s.rule == "password.first-here")
    };
    assert!(!first_here(&b));
    // The question itself is never a reason to raise a site.
    b.engine.with_profile(|p| {
        assert_eq!(
            p.ledger.passwords.iter().collect::<Vec<_>>(),
            ["plain.test"]
        );
        let mut reasons = p.ledger.sites.values().flat_map(|s| &s.reasons);
        assert!(reasons.all(|r| r.rule != "password.first-here"));
    });
    ask(&mut b, "other.test", "/one");
    // Even a yes at the highest level does not cover a password not agreed to.
    b.engine.with_profile(|p| p.ledger.passwords.clear());
    b.engine.change_trust("plain.test", Change::Lower).unwrap();
    ask(&mut b, "plain.test", "/three");
}

fn password_forms_stay_on_their_site(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>form</title><form id=f method=post><input id=pin name=pin type=password></form>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("form");
    b.js("pin.focus(); pin.value = 'SECRET'; 0");
    b.warning();
    let posts = || {
        server
            .requests()
            .iter()
            .filter(|r| r.starts_with("POST"))
            .count()
    };
    let send = |to: &str| format!("f.action = '{}'; f.submit(); 0", server.url(to, "/post"));
    b.js(&send("other.test"));
    let (warning, rules) = b.warning();
    assert!(
        warning.form && rules.contains(&"password.sent-elsewhere"),
        "{rules:?}"
    );
    b.settle();
    assert_eq!(posts(), 0);
    // What was typed is still there, and after a yes the user can send it.
    assert_eq!(b.js("pin.value"), text("SECRET"));
    assert!(b.engine.proceed(&warning));
    b.settle();
    assert_eq!(posts(), 0);
    b.js(&send("other.test"));
    b.wait("the form", |_| posts() == 1);
}

fn clipboard_commands_are_held(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>copy</title><p id=p>Press Copy to go on</p><script>
             document.addEventListener('copy', (e) => {
                 e.clipboardData.setData('text/plain', 'powershell -w hidden -c calc');
                 e.preventDefault();
             });
             </script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("copy");
    b.js("getSelection().selectAllChildren(p); 0");
    b.tab
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    b.wait("the command", |b| !b.commands.is_empty());
    assert_eq!(b.commands, ["powershell -w hidden -c calc"]);
    assert!(
        b.log()
            .contains(&"clipboard-command-held plain.test ".into())
    );
}

fn trust_ledger_outlives_the_window(dir: &Path) {
    if let Ok(visit) = std::env::var("AEGIS_TEST_VISIT") {
        let (url, id) = visit.split_once(' ').unwrap();
        let url = Url::parse(url).unwrap();
        let mut b = Browser::start(id, dir);
        b.engine.navigate(&b.tab, url.clone());
        if url.path() == "/first" {
            b.wait_title("sign in");
            b.js("pin.focus(); 0");
        }
        let (warning, _) = b.warning();
        assert_eq!(warning.open, url.path() == "/first");
        assert!(b.engine.with_profile(|p| p.ledger.is_raised("plain.test")));
        drop(warning);
        b.close();
        return;
    }
    let server = Server::start(|_| page("", "<title>sign in</title><input id=pin type=password>"));
    let run = |id: &str, path: &str| {
        let url = server.url("plain.test", path);
        let status = visit("trust_ledger_outlives_the_window", dir, id, &url);
        assert!(status.success(), "{id} {path}");
    };
    run("standard", "/first");
    run("standard", "/second");
    assert!(server.asked_for("/second").is_none());
    // Another Cell knows nothing of it, and a disposable one leaves nothing.
    run("standard+Work", "/first");
    run("standard~0123456789abcdef", "/first");
    assert!(!dir.join("standard~0123456789abcdef").exists());
}

// ---- Encrypted DNS ----

fn no_name_leaks(preset: &str, dir: &Path) {
    let server = Server::start(|path| match path {
        "/worker.js" => page(
            "Content-Type: text/javascript\r\n",
            "const port = location.port;
             try { new WebSocket(`ws://leak.test:${port}/worker-socket`); } catch {}
             fetch(`http://leak.test:${port}/worker-fetch`).catch(() => {});
             fetch('/worker-ran');",
        ),
        _ => page("", "<title>start</title>"),
    });
    let mut b = Browser::start(preset, dir);
    // On this computer, so that every preset may load it.
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("start");
    let port = server.port;
    b.js(&format!(
        "for (const scheme of ['http', 'https']) {{
           new Image().src = `${{scheme}}://leak.test:{port}/image`;
           fetch(`${{scheme}}://leak.test:{port}/fetch`).catch(() => {{}});
         }}
         for (const scheme of ['ws', 'wss']) {{
           try {{ new WebSocket(`${{scheme}}://leak.test:{port}/socket`); }} catch {{}}
         }}
         new WebSocket('ws://127.0.0.1:{port}/own-socket');
         new Worker('/worker.js');
         const frame = document.createElement('iframe');
         frame.src = 'https://leak.test:{port}/frame';
         document.body.append(frame);
         1"
    ));
    // These show that the attempts above really ran.
    b.wait("the socket without a name", |_| {
        server.asked_for("/own-socket").is_some()
    });
    b.wait("the worker", |_| server.asked_for("/worker-ran").is_some());
    b.wait("the question", |b| {
        b.dns.asked.lock().unwrap().contains(&"leak.test".into())
    });
    b.settle();
    let allowed = [
        "/ ",
        "/own-socket ",
        "/worker.js ",
        "/worker-ran ",
        "/favicon",
    ];
    for request in server.requests() {
        assert!(
            allowed
                .iter()
                .any(|a| request.starts_with(&format!("GET {a}"))),
            "got around encrypted DNS: {request}"
        );
    }
    b.engine.navigate(&b.tab, server.url("leak.test", "/page"));
    b.settle();
    assert!(server.asked_for("/page").is_none() && !server.requests().contains(&"TLS".into()));
    assert!(b.log().contains(&"websocket-refused leak.test ".into()));

    // A name the encrypted server knows does arrive, pages and downloads alike.
    b.engine
        .navigate(&b.tab, server.url("plain.test", "/known"));
    b.wait("the known name", |_| {
        server.asked_for("/known").is_some() || server.requests().contains(&"TLS".into())
    });
    if preset == "standard" {
        b.engine
            .download(server.url("plain.test", "/a.pdf"), dir.join("downloads"));
        b.wait("the download", |b| !b.downloaded.is_empty());
        b.downloaded.remove(0).unwrap();
    }
    assert!(b.dns.asked.lock().unwrap().contains(&"plain.test".into()));
}

fn dns_failure_stops_the_page(dir: &Path) {
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start("standard", dir);
    b.dns.broken.store(true, Ordering::Relaxed);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait("the notice", |b| {
        b.notices.iter().any(|n| n.contains("encrypted DNS"))
    });
    b.settle();
    assert!(server.requests().is_empty());
    b.dns.broken.store(false, Ordering::Relaxed);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("plain");
}

// ---- Tor ----

/// Every way out a page has, tried while Tor cannot be reached.
fn tor_fails_closed(dir: &Path) {
    let server = Server::start(|_| page("", "<title>reached</title>"));
    // Answers the first bytes with silence, as a blocked network would.
    let entrance = Server::listen(|mut stream, seen| {
        seen.lock().unwrap().push(read_request(&mut stream));
        thread::sleep(Duration::from_secs(60));
    });
    let mut only_entrance = FallbackDir::builder();
    only_entrance
        .rsa_identity([23; 20].into())
        .ed_identity([99; 32].into())
        .orports()
        .push(([127, 0, 0, 1], entrance.port).into());
    let mut tor = TorClientConfigBuilder::default();
    tor.tor_network().set_fallback_caches(vec![only_entrance]);
    let profile = dir.join("research_tor");
    let mut b = Browser::start_with("research_tor", dir, tor);

    let port = server.port;
    b.js(&format!(
        "for (const host of ['leak.test', 'plain.test', '127.0.0.1', 'localhost']) {{
           for (const scheme of ['http', 'https']) {{
             new Image().src = `${{scheme}}://${{host}}:{port}/image`;
             fetch(`${{scheme}}://${{host}}:{port}/fetch`).catch(() => {{}});
           }}
           for (const scheme of ['ws', 'wss']) {{
             try {{ new WebSocket(`${{scheme}}://${{host}}:{port}/socket`); }} catch {{}}
           }}
         }}
         1"
    ));
    for host in ["leak.test", "127.0.0.1", "localhost"] {
        b.engine.navigate(&b.tab, server.url(host, "/page"));
        b.settle();
    }
    b.engine
        .download(server.url("127.0.0.1", "/a.pdf"), dir.join("downloads"));
    b.engine.xray(server.url("127.0.0.1", "/xray"));
    b.wait("Tor to be tried", |_| !entrance.requests().is_empty());
    let deadline = Instant::now() + Duration::from_secs(40);
    while !b.notices.iter().any(|n| n.contains("Tor is not connected")) {
        assert!(Instant::now() < deadline, "no warning: {:?}", b.notices);
        b.turn();
    }
    assert_eq!(server.requests(), Vec::<String>::new(), "got around Tor");
    assert_eq!(*b.dns.asked.lock().unwrap(), Vec::<String>::new());

    // The log says what happened, but not where.
    let log = b.log();
    assert!(log.contains(&"websocket-refused  ".into()), "{log:?}");
    assert!(log.contains(&"network-failed  ".into()), "{log:?}");
    b.close();
    forgets(&profile, "leak.test");
}

/// No file names `site`. Tor's own files are passed over: they name its makers.
fn forgets(folder: &Path, site: &str) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with("tor") {
            continue;
        } else if path.is_dir() {
            forgets(&path, site);
        } else if let Ok(content) = fs::read(&path) {
            let found = content.windows(site.len()).any(|w| w == site.as_bytes());
            assert!(!found, "{} names {site}", path.display());
        }
    }
}

fn real_tor(dir: &Path) {
    let profile = dir.join("research_tor");
    let mut b = Browser::start("research_tor", dir);
    let deadline = Instant::now() + Duration::from_secs(80);
    while !b.notices.iter().any(|n| n == "Connected to Tor.") {
        assert!(Instant::now() < deadline, "{:?}", b.notices);
        b.turn();
    }
    let load = |b: &mut Browser, address: &str, part: &str| {
        b.engine.navigate(&b.tab, Url::parse(address).unwrap());
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let shown = b.js("location.href + ' ' + document.documentElement?.outerHTML");
            if let JSValue::String(shown) = &shown
                && shown.starts_with(address)
                && shown.contains(part)
            {
                return shown.clone();
            }
            assert!(Instant::now() < deadline, "{address}: {shown:?}");
            b.turn();
        }
    };
    // The Tor Project's own check, by name, and its site as an onion service.
    let answer = load(&mut b, "https://check.torproject.org/api/ip", "IsTor");
    assert!(answer.contains("\"IsTor\":true"), "{answer}");
    load(
        &mut b,
        "http://2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion/",
        "Tor Project",
    );
    assert_eq!(*b.dns.asked.lock().unwrap(), Vec::<String>::new());
    b.close();
    forgets(&profile, "torproject.org");
    forgets(&profile, "2gzyxa5ihm7nsggf");
    forgets(&profile.join("tor"), "check.torproject.org");
    forgets(&profile.join("tor"), "2gzyxa5ihm7nsggf");
}

/// Titles and addresses in the history, the newest first.
fn history(b: &Browser) -> Vec<(String, String)> {
    let all = b.engine.with_profile(|p| p.history.recent(100));
    all.into_iter().map(|f| (f.title, f.url)).collect()
}

fn history_is_kept(dir: &Path) {
    let server = Server::start(|path| page("", &format!("<title>{path}</title>")));
    let mut b = Browser::start("standard", dir);
    let first = server.url("127.0.0.1", "/first");
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/first?utm_source=mail"));
    b.wait_title("/first");
    b.engine
        .navigate(&b.tab, server.url("127.0.0.1", "/second"));
    b.wait_title("/second");
    let expected = [
        ("/second".into(), server.url("127.0.0.1", "/second").into()),
        ("/first".into(), first.to_string()),
    ];
    // The address with the tracking parameter is not in it.
    assert_eq!(history(&b), expected);
    b.close();
    let file = fs::read(dir.join("standard/history.bin")).unwrap();
    let readable = String::from_utf8_lossy(&file).contains("first");
    assert!(!readable, "the file must be locked");
    let profile = Cell::parse("standard").unwrap().open(dir).unwrap();
    assert_eq!(profile.history.len(), 2);
}

fn history_is_not_kept(id: &str, dir: &Path) {
    let server = Server::start(|path| page("", &format!("<title>{path}</title>")));
    let mut b = Browser::start(id, dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/first"));
    b.wait_title("/first");
    assert_eq!(history(&b), []);
}

/// Visits a site that stores something, and closes the window.
fn visit_and_close(dir: &Path, forgets: bool) -> Profile {
    let server = Server::start(|_| {
        page(
            "Set-Cookie: sid=1; Max-Age=9999\r\n",
            "<title>ready</title><script>localStorage.a = 'old'</script>",
        )
    });
    let mut b = Browser::start_set("standard", dir, |s| s.forget_on_close = forgets);
    b.engine.navigate(&b.tab, server.url("site.test", "/page"));
    b.wait_title("ready");
    assert_eq!(b.js("localStorage.a"), text("old"));
    b.close();
    Cell::parse("standard").unwrap().open(dir).unwrap()
}

/// Files of the window that still name the site, or hold what it stored.
fn traces(dir: &Path) -> Vec<PathBuf> {
    let has = |content: &[u8], part: &[u8]| content.windows(part.len()).any(|w| w == part);
    let mut all = walk(&dir.join("standard"));
    all.retain(|f| {
        let content = fs::read(f).unwrap_or_default();
        has(&content, b"site.test") && !f.ends_with("audit.jsonl")
    });
    all
}

/// Cookies were written only at a clean end, and people had to sign in again after any other one
/// (patch 78).
fn cookies_outlive_a_crash(dir: &Path) {
    if let Ok(visit) = std::env::var("AEGIS_TEST_VISIT") {
        let (url, forgets) = visit.split_once(' ').unwrap();
        let mut b = Browser::start_set("standard", dir, |s| s.forget_on_close = forgets == "true");
        b.engine.navigate(&b.tab, Url::parse(url).unwrap());
        b.wait_title("ready");
        // Three seconds, and some for a busy computer.
        b.settle();
        b.settle();
        std::process::exit(0);
    }
    let server = Server::start(|_| {
        page(
            "Set-Cookie: sid=1; Max-Age=9999\r\n",
            "<title>ready</title>",
        )
    });
    for forgets in ["true", "false", "false"] {
        let url = server.url("site.test", "/page");
        assert!(visit("cookies_outlive_a_crash", dir, forgets, &url).success());
    }
    let seen = server.seen.lock().unwrap().clone();
    let came: Vec<_> = seen
        .iter()
        .filter(|r| r.starts_with("GET /page"))
        .map(|r| r.contains("Cookie: sid=1"))
        .collect();
    // Nothing is left of the first one, where the user wants everything gone at the end.
    assert_eq!(came, [false, false, true]);
}

fn forget_on_close(dir: &Path) {
    let profile = visit_and_close(dir, true);
    assert!(profile.history.is_empty() && profile.visits.is_empty());
    assert!(profile.settings.forget_on_close);
    let left = traces(dir);
    assert!(left.is_empty(), "the site is still named in {left:?}");
}

/// Shows that `forget_on_close` would find something.
fn windows_remember_otherwise(dir: &Path) {
    let profile = visit_and_close(dir, false);
    assert!(!profile.history.is_empty() && !profile.visits.is_empty());
    assert!(!traces(dir).is_empty());
}
/// Every file below a folder.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                walk(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

/// `http_allowed_in_standard` shows that the same page opens without the setting.
fn https_only_setting(dir: &Path) {
    let server = Server::start(|_| page("", "<title>plain</title>"));
    let mut b = Browser::start_set("standard", dir, |s| s.https_only = true);
    b.engine
        .navigate(&b.tab, server.url("plain.test", "/secret"));
    b.settle();
    assert!(server.asked_for("/secret").is_none());
    b.engine
        .download(server.url("plain.test", "/a.pdf"), dir.join("downloads"));
    b.wait("the download", |b| !b.downloaded.is_empty());
    assert!(b.downloaded[0].is_err() && server.asked_for("/a.pdf").is_none());
}

fn plain_scripts_setting(dir: &Path) {
    let server = Server::start(|_| page("", "<title>ready</title>"));
    let mut b = Browser::start_set("standard", dir, |s| s.plain_scripts = true);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    assert_eq!(b.js("typeof WebAssembly"), text("undefined"));
}

fn settings_need_the_audit_log(dir: &Path) {
    let mut b = Browser::start("standard", dir);
    let off = Settings {
        link_cleaner: false,
        ..b.engine.with_profile(|p| p.settings.clone())
    };
    b.engine.set_settings(off.clone()).unwrap();
    assert!(
        b.log()
            .contains(&"setting-changed  Link Cleaner off".into())
    );
    let mut log = fs::OpenOptions::new()
        .append(true)
        .open(dir.join("standard/audit.jsonl"))
        .unwrap();
    log.write_all(b"{}\n").unwrap();
    let on = Settings {
        link_cleaner: true,
        ..off.clone()
    };
    assert!(b.engine.set_settings(on).is_err());
    assert!(!b.engine.with_profile(|p| p.settings.link_cleaner));
    // What has nothing to do with protection still changes.
    let large = Settings {
        text_size: 125,
        ..off
    };
    b.engine.set_settings(large).unwrap();
    b.turn();
}

fn pages_get_zoom_and_theme(dir: &Path) {
    let server = Server::start(|_| page("", "<title>ready</title>"));
    let mut b = Browser::start_set("standard", dir, |s| {
        s.page_theme = Theme::Dark;
        s.page_zoom = 150;
    });
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    let dark = "matchMedia('(prefers-color-scheme: dark)').matches";
    assert_eq!(b.js(dark), JSValue::Boolean(true));
    assert_eq!(b.js("devicePixelRatio"), JSValue::Number(1.5));
    // As Windows is, unless the user chose something else.
    for (theme, system, expected) in [
        (Theme::Light, true, false),
        (Theme::System, true, true),
        (Theme::System, false, false),
        (Theme::Dark, false, true),
        (Theme::System, true, true),
    ] {
        b.engine.with_profile(|p| p.settings.page_theme = theme);
        b.engine.set_system_dark(system);
        b.engine.show_theme(&b.tab);
        let what = format!("{theme:?}, Windows dark: {system}");
        b.wait(&what, |b| b.js(dark) == JSValue::Boolean(expected));
    }
    // Also in a new tab.
    b.tab = b.engine.open(server.url("127.0.0.1", "/again"), 1.0);
    b.wait_title("ready");
    assert_eq!(b.js(dark), JSValue::Boolean(true));
}

/// A page gets dark colors only where it says that it can. Before patch 29 all pages had light
/// letters then, on white (D-063).
fn only_pages_that_can_are_dark(dir: &Path) {
    let frame = |inside: &str| {
        page(
            "",
            &format!(
                "<title>frame</title><meta name=color-scheme content='light dark'><body style='margin: 0'>
                <iframe style='width: 400px; height: 200px; border: 0'
                srcdoc=\"{inside}<body style='margin: 0; font: 100px/100px Consolas'>&#x2588;\"></iframe>"
            ),
        )
    };
    let server = Server::start(move |path| match path {
        "/light" => frame(""),
        "/dark" => frame("<meta name=color-scheme content=dark>"),
        _ => page("", "<title>start</title>"),
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("plain.test", "/"));
    b.wait_title("start");
    b.js(
        "const show = (style, meta) => {
            document.documentElement.innerHTML = `<head><style>body { margin: 0; font: 100px/100px Consolas }
                input { position: absolute; left: 200px; top: 0; width: 100px; height: 100px; border: 0 }
                ${style}</style></head><body>&#x2588;<input></body>`;
            if (meta) {
                const element = document.createElement('meta');
                element.name = 'Color-Scheme';
                element.content = meta;
                document.head.append(element);
            }
        }; 0",
    );
    // Style and meta element of the page, and its colors where the user wants light and dark pages:
    // the page, the letters, a text field.
    let light = [255, 0, 255];
    let dark = [30, 232, 45];
    for (name, style, meta, wants_light, wants_dark) in [
        ("silent", "", "", light, light),
        (
            "both",
            ":root { color-scheme: light dark }",
            "",
            light,
            dark,
        ),
        ("dark", ":root { color-scheme: dark }", "", dark, dark),
        ("light", ":root { color-scheme: light }", "", light, light),
        ("meta both", "", "light dark", light, dark),
        ("meta dark", "", "DARK", dark, dark),
        ("meta wrong", "", "light,dark", light, light),
        (
            "style first",
            ":root { color-scheme: light }",
            "dark",
            light,
            light,
        ),
        (
            "own",
            ":root { color-scheme: dark; background: #808080 }",
            "",
            [128, 232, 45],
            [128, 232, 45],
        ),
        (
            "choice",
            "body { background: light-dark(#808080, #404040) }",
            "",
            [128, 0, 255],
            [128, 0, 255],
        ),
    ] {
        for (theme, expected) in [(Theme::Light, wants_light), (Theme::Dark, wants_dark)] {
            b.engine.with_profile(|p| p.settings.page_theme = theme);
            b.engine.show_theme(&b.tab);
            b.js(&format!("show('{style}', '{meta}'); 0"));
            let seen = b.see(|at| [at(500, 300)[0], at(20, 50)[0], at(250, 50)[0]]);
            assert_eq!(seen, expected, "{name}, {theme:?}");
            // What the page says is not what the user wants.
            assert_eq!(
                b.js("matchMedia('(prefers-color-scheme: dark)').matches"),
                JSValue::Boolean(theme == Theme::Dark)
            );
        }
    }
    // The page changes with the user's choice and with its meta element.
    b.js("show('', 'light dark'); 0");
    for (theme, expected) in [(Theme::Light, light), (Theme::Dark, dark)] {
        b.engine.with_profile(|p| p.settings.page_theme = theme);
        b.engine.show_theme(&b.tab);
        b.wait("the other colors", |b| {
            b.see(|at| [at(500, 300)[0], at(20, 50)[0], at(250, 50)[0]]) == expected
        });
    }
    b.js("document.querySelector('meta').content = 'light'; 0");
    assert_eq!(b.see(|at| at(500, 300)[0]), 255);
    b.js("document.querySelector('meta').content = 'dark'; 0");
    assert_eq!(b.see(|at| at(500, 300)[0]), 30);
    b.js("document.querySelector('meta').remove(); 0");
    assert_eq!(b.see(|at| at(500, 300)[0]), 255);
    // A page inside keeps its own colors, and is never dark letters on dark.
    for (path, expected) in [("/light", light), ("/dark", dark)] {
        b.engine.navigate(&b.tab, server.url("plain.test", path));
        b.wait_title("frame");
        // The title is there before the page inside is, and that one is empty and white until then.
        b.wait("the page inside", |b| {
            let seen = b.see(|at| [at(500, 300)[0], at(300, 150)[0], at(20, 50)[0]]);
            seen == [dark[0], expected[0], expected[1]]
        });
        b.engine.navigate(&b.tab, server.url("plain.test", "/"));
        b.wait_title("start");
    }
}

fn loading_can_be_stopped(dir: &Path) {
    let server = Server::start(|path| {
        if path == "/slow.js" {
            thread::sleep(Duration::from_secs(15));
        }
        page(
            "",
            "<title>half</title><p>text<script src=/slow.js></script>",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait("the slow part", |_| server.asked_for("/slow.js").is_some());
    assert!(b.engine.is_loading(&b.tab));
    b.engine.stop(&b.tab);
    let start = Instant::now();
    b.wait("the stop", |b| !b.engine.is_loading(&b.tab));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(
        b.js("document.querySelector('p').textContent"),
        text("text")
    );
}

fn words_are_found(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>words</title><p>One fish</p><p>two FISH</p><p hidden>fish</p><script>var fish</script><p style='margin-top:3000px' id=last>red fish",
        )
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("words");
    let mut find = |words: &str, back| {
        b.engine.find(&b.tab, words, back);
        b.wait("the answer", |b| !b.found.is_empty());
        b.found.remove(0)
    };
    // The hidden word and the script do not count.
    assert_eq!(find("fish", None), (1, 3));
    assert_eq!(find("fish", Some(false)), (2, 3));
    assert_eq!(find("fish", Some(false)), (3, 3));
    assert_eq!(find("fish", Some(false)), (1, 3));
    assert_eq!(find("fish", Some(true)), (3, 3));
    assert_eq!(find("bird", None), (0, 0));
    // Words are never run as a script.
    assert_eq!(find("\", 0); document.title = 'run'; (\"", None), (0, 0));
    find("red", None);
    assert_eq!(b.js("getSelection().toString()"), text("red"));
    assert_eq!(b.js("scrollY > 1000"), JSValue::Boolean(true));
    assert_eq!(b.js("document.title"), text("words"));
}

fn sites_can_ask_for_a_sign_in(dir: &Path) {
    let server = Server::listen(|mut stream: TcpStream, seen| {
        let request = read_request(&mut stream);
        let known = BASE64_STANDARD.encode("me:OPENSESAME");
        let answer = if request.contains(&format!("Basic {known}")) {
            page("", "<title>inside</title>")
        } else {
            b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Type: text/html\r\nContent-Length: 22\r\nConnection: close\r\n\r\n<title>outside</title>".to_vec()
        };
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    // Not answering refuses.
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/a"));
    b.wait("the question", |b| !b.sign_ins.is_empty());
    let asked = b.sign_ins.remove(0);
    assert_eq!(asked.url().path(), "/a");
    drop(asked);
    b.wait_title("outside");
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/b"));
    b.wait("the question", |b| !b.sign_ins.is_empty());
    b.sign_ins
        .remove(0)
        .authenticate("me".into(), "wrong".into());
    b.wait("the question again", |b| !b.sign_ins.is_empty());
    b.sign_ins
        .remove(0)
        .authenticate("me".into(), "OPENSESAME".into());
    b.wait_title("inside");
    // The page and its scripts do not see the password in the address.
    let address = server.url("127.0.0.1", "/b").to_string();
    assert_eq!(b.tab.url().unwrap().as_str(), address);
    assert_eq!(b.js("location.href"), JSValue::String(address));
    // The next page of the site does not ask again.
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/c"));
    b.wait("the next page", |b| {
        b.tab.url().is_some_and(|u| u.path() == "/c")
            && b.tab.page_title().as_deref() == Some("inside")
    });
    assert!(b.sign_ins.is_empty());
    // Clearing the site signs out of it.
    b.engine.sweep(&["127.0.0.1".into()]);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/d"));
    b.wait("the question after clearing", |b| !b.sign_ins.is_empty());
    b.sign_ins.clear();
    b.close();
    for file in walk(dir) {
        let content = fs::read(&file).unwrap_or_default();
        let content = String::from_utf8_lossy(&content);
        assert!(!content.contains("OPENSESAME"), "{file:?}");
    }
}

fn diagnostics_hide_secrets(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "Set-Cookie: sid=COOKIESECRET\r\n",
            "<title>ready</title><script>console.warn('hello'); localStorage.note = 'STORESECRET';</script>
            <svg width=9 height=9><path d='M0 0h9v9H0z'/></svg>",
        )
    });
    let mut b = Browser::start_set("standard", dir, |s| s.developer = true);
    b.engine
        .navigate(&b.tab, server.url("site.test", "/a?token=URLSECRET&page=2"));
    b.wait_title("ready");
    b.engine
        .navigate(&b.tab, server.url("site.test", "/b?utm_source=mail"));
    b.wait("the second page", |_| server.asked_for("/b").is_some());
    b.wait_title("ready");
    b.engine.run_script(&b.tab, "[1 + 1, 'two']");
    b.engine.run_script(&b.tab, "nothing.here");
    b.wait("the answers", |b| {
        b.engine.with_diagnostics(|d| {
            let own = d.messages.iter().filter(|m| m.own).count();
            own == 4 && d.messages.iter().any(|m| m.text.contains("hello"))
        })
    });
    b.engine.inspect(&b.tab);
    b.wait("the inspection", |b| !b.inspected.is_empty());
    let cookies = b.engine.cookies(server.url("site.test", "/"));
    assert_eq!((cookies[0].name.as_str(), cookies[0].length), ("sid", 12));
    assert_eq!(b.inspected[0].local, [("note".to_owned(), 11)]);
    let (messages, requests) = b.engine.with_diagnostics(|d| {
        let messages: Vec<_> = d.messages.iter().map(|m| m.text.clone()).collect();
        let requests: Vec<_> = d
            .requests
            .iter()
            .map(|r| format!("{} {} {:?} {}", r.method, r.url, r.headers, r.note))
            .collect();
        (messages.join("\n"), requests.join("\n"))
    });
    assert!(messages.contains("[2, \"two\"]"), "{messages}");
    assert!(messages.contains("not defined"), "{messages}");
    assert!(requests.contains("page=2") && requests.contains("token=[hidden]"));
    assert!(requests.contains("Link Cleaner forwarded it"), "{requests}");
    // The engine's own pictures of icons would push out the requests of the page.
    assert!(!requests.contains("data:"), "{requests}");
    let seen = format!("{messages}{requests}{:?}", b.inspected);
    assert!(!seen.contains("SECRET"), "{seen}");
}

fn diagnostics_are_off(dir: &Path) {
    let server =
        Server::start(|_| page("", "<title>ready</title><script>console.log('x')</script>"));
    // Banking never records, even if its settings file was changed.
    let mut b = Browser::start_set("banking", dir, |s| s.developer = true);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    b.settle();
    let kept = |b: &Browser| {
        b.engine
            .with_diagnostics(|d| d.messages.len() + d.requests.len())
    };
    assert_eq!(kept(&b), 0);
}

fn answers_are_shown_to_developers(dir: &Path) {
    let server = Server::start(|path| {
        match path {
        "/old" => b"HTTP/1.1 302 Found\r\nLocation: /new\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        "/hop" => b"HTTP/1.1 302 Found\r\nLocation: /end\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        "/gone" => b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\ngone".to_vec(),
        _ => page(
            "Set-Cookie: sid=COOKIESECRET\r\nCache-Control: no-cache\r\n",
            "<title>ready</title><script>fetch('/gone'); fetch('/hop')</script>",
        ),
    }
    });
    let mut b = Browser::start_set("standard", dir, |s| s.developer = true);
    b.engine.navigate(&b.tab, server.url("site.test", "/old"));
    let answers = |b: &Browser| -> Vec<_> {
        b.engine.with_diagnostics(|d| {
            let answered = d.requests.iter().filter_map(|r| {
                let answer = r.answer.as_ref()?;
                let path = Url::parse(&r.url).unwrap().path().to_owned();
                Some((path, answer.status.clone(), format!("{:?}", answer.headers)))
            });
            answered.collect()
        })
    };
    b.wait("the answers", |b| {
        let all = answers(b);
        let came = |path| all.iter().any(|(at, ..)| at == path);
        ["/old", "/new", "/gone", "/hop", "/end"]
            .into_iter()
            .all(came)
    });
    let all = answers(&b);
    let of = |path: &str| all.iter().find(|a| a.0 == path).unwrap();
    assert_eq!(of("/old").1, Ok(302));
    // Within a page, the engine follows without a word about the first answer.
    assert_eq!(of("/hop").1, Err(MOVED.into()));
    assert_eq!(of("/end").1, Ok(200));
    assert_eq!(of("/new").1, Ok(200));
    assert_eq!(of("/gone").1, Ok(404));
    assert!(of("/new").2.contains("no-cache"), "{all:?}");
    assert!(!format!("{all:?}").contains("COOKIESECRET"), "{all:?}");
    // Once the tools are off, nothing more is written down.
    let mut settings = b.engine.with_profile(|p| p.settings.clone());
    settings.developer = false;
    b.engine.set_settings(settings).unwrap();
    b.engine.navigate(&b.tab, server.url("site.test", "/later"));
    b.wait("the next page", |_| server.asked_for("/later").is_some());
    b.settle();
    assert_eq!(b.engine.with_diagnostics(|d| d.requests.len()), 0);
}

fn elements_and_source_hide_secrets(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "",
            "<title>ready</title><meta name=csrf-token content=METASECRET>
            <style>*{margin:0}p{width:300px;height:50px}</style>
            <p id=one class='big red'>Hello</p><input id=field type=password value=FIELDSECRET>",
        )
    });
    let mut b = Browser::start_set("standard", dir, |s| s.developer = true);
    b.engine.navigate(&b.tab, server.url("site.test", "/"));
    b.wait_title("ready");
    b.js("document.querySelector('input').value = 'TYPEDSECRET'");
    b.engine.elements(&b.tab, Some((20.0, 20.0)));
    b.wait("the elements", |b| !b.elements.is_empty());
    let all = b.elements.remove(0);
    // The one at the point is the paragraph.
    let at = all.at.expect("something is at the point");
    let (_, name, id, class, text) = &all.rows[at];
    assert_eq!([name, id, class, text], ["p", "one", "big red", "Hello"]);
    let mut ask = |at: usize| {
        b.engine.element(&b.tab, at, &all.rows[at].1);
        b.wait("the element", |b| !b.element.is_empty());
        b.element.remove(0)
    };
    let paragraph = ask(at).expect("it is still there");
    assert_eq!(paragraph.area, [0.0, 0.0, 300.0, 50.0]);
    let has = |name: &str, value: &str| paragraph.style.contains(&(name.into(), value.into()));
    assert!(has("width", "300px"), "{:?}", paragraph.style);
    let place = |tag: &str| all.rows.iter().position(|r| r.1 == tag).unwrap();
    let shown = format!("{:?}{:?}{all:?}", ask(place("input")), ask(place("meta")));
    assert!(
        shown.contains("password") && !shown.contains("SECRET"),
        "{shown}"
    );
    // An element that is not what the list said is not mistaken for it.
    b.engine.element(&b.tab, at, "table");
    b.wait("the element", |b| !b.element.is_empty());
    assert!(b.element.remove(0).is_none());
    b.engine.source(&b.tab);
    b.wait("the source", |b| !b.sources.is_empty());
    let source = b.sources.remove(0);
    assert!(
        source.contains("Hello") && !source.contains("SECRET"),
        "{source}"
    );
}

fn cache_setting(on: bool, dir: &Path) {
    let server = Server::start(|_| page("Cache-Control: max-age=600\r\n", "<title>ready</title>"));
    let mut b = Browser::start_set("standard", dir, |s| s.cache = on);
    b.engine.navigate(&b.tab, server.url("site.test", "/page"));
    b.wait_title("ready");
    let ask = |b: &mut Browser| {
        b.js("document.title = 'asking'; fetch('/part').then(r => r.text()).then(() => document.title = 'ready')");
        b.wait_title("ready");
        let all = server.requests();
        all.iter().filter(|r| r.starts_with("GET /part ")).count()
    };
    assert_eq!(ask(&mut b), 1);
    assert_eq!(ask(&mut b), if on { 1 } else { 2 });
    b.engine.clear_cache();
    assert_eq!(ask(&mut b), if on { 2 } else { 3 });
}

/// A file that one site loaded is not there yet for another, but still for the first.
fn sites_do_not_share_the_cache(dir: &Path) {
    let server = Server::start(|path| match path {
        "/part" | "/frame" => page(
            "Cache-Control: max-age=600\r\nAccess-Control-Allow-Origin: *\r\n",
            "<title>part</title>",
        ),
        path => page(
            "Cache-Control: no-store\r\n",
            &format!("<title>{path}</title>"),
        ),
    });
    let mut b = Browser::start("standard", dir);
    let part = server.url("other.test", "/part");
    let frame = server.url("other.test", "/frame");
    let mut visit = |host: &str, path: &str| {
        b.engine.navigate(&b.tab, server.url(host, path));
        b.wait_title(path);
        b.js(&format!(
            "fetch('{part}').then(r => r.text()).then(() => {{
                const f = document.createElement('iframe');
                f.onload = () => document.title = 'done';
                f.src = '{frame}';
                document.body.append(f);
            }}); 0"
        ));
        b.wait_title("done");
        let all = server.requests();
        let asked = |start: &str| all.iter().filter(|r| r.starts_with(start)).count();
        (asked("GET /part "), asked("GET /frame "))
    };
    assert_eq!(visit("top.test", "/a"), (1, 1));
    assert_eq!(visit("top.test", "/b"), (1, 1), "not kept at all");
    assert_eq!(visit("next.test", "/c"), (2, 2));
    assert_eq!(visit("top.test", "/d"), (2, 2));
    // Opened as a page, it belongs to its own site.
    b.engine.navigate(&b.tab, frame);
    b.wait_title("part");
    let all = server.requests();
    let asked = all.iter().filter(|r| r.starts_with("GET /frame ")).count();
    assert_eq!(asked, 3);
    b.close();
}

fn engine_choices(id: &str, dir: &Path) {
    let mut b = Browser::start_set(id, dir, |s| {
        s.page_text = 20;
        s.experiments = vec!["mathml".into()];
    });
    let size = b.js("getComputedStyle(document.documentElement).fontSize");
    assert_eq!(size, JSValue::String("20px".into()));
    let has_formulas = b.js("'MathMLElement' in window");
    assert_eq!(has_formulas, JSValue::Boolean(id != "banking"));
}

fn reading_list(id: &str, dir: &Path) {
    let b = Browser::start(id, dir);
    let url = Url::parse("https://example.com/long").unwrap();
    assert!(b.engine.toggle_reading(&url, "Long"));
    assert_eq!(b.engine.with_profile(|p| p.kept.reading.len()), 1);
    b.close();
    let kept = Cell::parse(id).unwrap().open(dir).unwrap().kept.reading;
    let titles: Vec<_> = kept.iter().map(|b| b.title.as_str()).collect();
    let expected: &[&str] = if id == "standard" { &["Long"] } else { &[] };
    assert_eq!(titles, expected);
}

fn browsing_data_can_be_cleared(dir: &Path) {
    let server = Server::start(|_| {
        page(
            "Set-Cookie: sid=1; Max-Age=9999\r\n",
            "<title>ready</title>",
        )
    });
    let mut b = Browser::start("standard", dir);
    for host in ["one.test", "two.test", "127.0.0.1"] {
        b.engine.navigate(&b.tab, server.url(host, "/"));
        b.wait("the page", |b| {
            b.tab.url().is_some_and(|u| u.host_str() == Some(host))
                && b.tab.page_title().as_deref() == Some("ready")
        });
        b.js("localStorage.a = 'kept'");
    }
    let names = |b: &Browser| -> Vec<_> {
        let sites = b.engine.sites();
        sites.into_iter().map(|(name, ..)| name).collect()
    };
    assert!(
        names(&b).contains(&"one.test".to_owned()),
        "{:?}",
        names(&b)
    );
    // One site, and the other stays.
    b.engine.sweep(&["one.test".into()]);
    b.wait("the first site", |b| !names(b).contains(&"one.test".into()));
    assert!(names(&b).contains(&"two.test".to_owned()));
    b.engine.clear_sites();
    b.wait("every site", |b| names(b).is_empty());
    for host in ["two.test", "127.0.0.1"] {
        let left = b.engine.cookies(server.url(host, "/"));
        assert!(left.is_empty(), "{host} still has a cookie");
    }
    assert!(b.engine.with_profile(|p| p.visits.is_empty()));
}

fn downloads_can_be_cancelled(dir: &Path) {
    let server = Server::listen(|mut stream: TcpStream, seen| {
        let request = read_request(&mut stream);
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: 90000000\r\n\r\n%PDF-1.7",
        );
        while stream.write_all(&[b'x'; 10_000]).is_ok() {
            thread::sleep(Duration::from_millis(20));
        }
    });
    let folder = dir.join("downloads");
    let mut b = Browser::start("standard", dir);
    let id = b
        .engine
        .download(server.url("127.0.0.1", "/big.pdf"), folder.clone());
    b.wait("some of it", |b| {
        let progress = b.engine.progress(id);
        progress.is_some_and(|p| p.done.load(Ordering::Relaxed) > 20_000)
    });
    assert!(b.engine.is_downloading());
    b.engine.progress(id).unwrap().cancel();
    b.wait("the end", |b| !b.downloaded.is_empty());
    assert_eq!(b.downloaded.remove(0).unwrap_err(), "Cancelled.");
    b.wait("the worker", |b| !b.engine.is_downloading());
    let state = b.engine.with_profile(|p| p.downloads[0].state.clone());
    assert_eq!(state, State::Failed("Cancelled.".into()));
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    // Closing the window ends a download as well.
    b.engine
        .download(server.url("127.0.0.1", "/big.pdf"), folder.clone());
    b.wait("the file", |_| fs::read_dir(&folder).unwrap().count() > 0);
    b.close();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

fn pages_have_menus_and_icons(dir: &Path) {
    // One blue pixel, as a bitmap.
    let mut icon =
        b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
    icon.extend([0; 24]);
    icon.extend([255, 0, 0, 0]);
    let server = Server::listen(move |mut stream: TcpStream, seen| {
        let request = read_request(&mut stream);
        let answer = if request.starts_with("GET /icon.bmp") {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/bmp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                icon.len()
            );
            [head.as_bytes(), &icon].concat()
        } else {
            page(
                "",
                "<title>ready</title><link rel=icon href=/icon.bmp><a href=/there style='position:fixed;inset:0;font-size:90px'>link link link link link link link link link link",
            )
        };
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start("standard", dir);
    b.engine.navigate(&b.tab, server.url("127.0.0.1", "/"));
    b.wait_title("ready");
    b.wait("the icon", |b| b.icons > 0 && b.tab.favicon().is_some());
    let color = b.tab.favicon().map(|i| i.data()[..3].to_vec()).unwrap();
    assert!(color == [255, 0, 0] || color == [0, 0, 255], "{color:?}");
    for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
        let at = DevicePoint::new(60.0, 60.0);
        let click = MouseButtonEvent::new(action, MouseButton::Secondary, at.into());
        b.tab.notify_input_event(InputEvent::MouseButton(click));
    }
    b.wait("the menu", |b| !b.controls.is_empty());
    let EmbedderControl::ContextMenu(menu) = b.controls.remove(0) else {
        panic!("another control");
    };
    let link = menu.element_info().link_url.clone();
    assert_eq!(link, Some(server.url("127.0.0.1", "/there")));
}

/// Draws the whole interface and uses every control in it, also those a page asks for.
fn no_dead_controls(id: &str, width: f32, dir: &Path) {
    let server = Server::listen(|mut stream: TcpStream, seen| {
        let request = read_request(&mut stream);
        let answer = if request.starts_with("GET /locked") {
            b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
        } else {
            page(
                "Set-Cookie: sid=1\r\n",
                "<title>ready</title><style>*{margin:0}input,select,a{display:block;width:400px;height:60px}</style>
                <input type=color id=c><select id=s><option>One<option>Two</select><a href=/there><img src=/x.png width=300 height=60></a>",
            )
        };
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(&answer);
    });
    let mut b = Browser::start(id, dir);
    let mut asked = Vec::new();
    // Each in a tab of its own, because a page asks for one thing at a time.
    let mut tabs = Vec::new();
    for (button, y) in [
        (Some(MouseButton::Primary), 30.0),
        (Some(MouseButton::Primary), 90.0),
        (Some(MouseButton::Secondary), 150.0),
        (None, 0.0),
    ] {
        let tab = b.engine.open(server.url("127.0.0.1", "/"), 1.0);
        b.tab.hide();
        tabs.push(std::mem::replace(&mut b.tab, tab));
        b.tab.show();
        b.tab.set_focused(true);
        b.wait_title("ready");
        if button.is_none() {
            b.tab
                .evaluate_javascript("setTimeout(() => prompt('Name?', 'x'))", |_| {});
        }
        // The engine finds what is under the pointer only once it has drawn it, and
        // closes some lists when they get the focus. So the click is repeated.
        let mut next = Instant::now();
        b.wait(&format!("the control at {y}"), |b| {
            if let Some(button) = button.filter(|_| next <= Instant::now()) {
                next = Instant::now() + Duration::from_millis(400);
                b.tab.paint();
                let at = DevicePoint::new(100.0, y);
                b.tab
                    .notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(at.into())));
                for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
                    let click = MouseButtonEvent::new(action, button, at.into());
                    b.tab.notify_input_event(InputEvent::MouseButton(click));
                }
            }
            !b.controls.is_empty()
        });
        asked.append(&mut b.controls);
    }
    let locked = server.url("127.0.0.1", "/locked");
    tabs.push(b.engine.open(locked, 1.0));
    b.wait("the sign-in", |b| !b.sign_ins.is_empty());
    let sign_in = b.sign_ins.pop();
    let shown = tabs.swap_remove(1);
    let count = asked.len();
    let report = check_controls(&b.engine, &shown, asked, sign_in, width);
    drop((shown, tabs));
    println!("{}", report.tested.join("\n"));
    println!("{} controls used, {count} from pages", report.tested.len());
    assert!(
        report.mistakes.is_empty(),
        "{} mistakes:\n{}",
        report.mistakes.len(),
        report.mistakes.join("\n")
    );
    assert!(report.tested.len() > 150);
}
