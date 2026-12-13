//! The engine process: plays the project to the routed MIDI ports, takes keys (network viewer,
//! Pi keyboard) and controller input, draws the text screen, and autosaves. Ports that drop
//! off and come back (network sessions, USB devices) are reconnected while it runs.
//! Usage: seq-engine [--state P] [--library DIR] [--routing P] [--profile P] [--port N]
//!                   [--tty /dev/tty1] [--keyboard auto|PATH] [--seconds N] [--print] [--stats]

use seq_engine::control::{Feedback, Mirror, Profile};
use seq_engine::keys::KeyEvent;
use seq_engine::library::Library;
use seq_engine::midi::{Outputs, Routing};
use seq_engine::model::Instrument;
use seq_engine::ports::{wiring, Wiring};
use seq_engine::remote::{self, Display};
use seq_engine::screen::Screen;
use seq_engine::sequencer::{Event, Sequencer};
use seq_engine::state::{load, save_bytes, Autosave};
use seq_engine::ui::App;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::time::{Duration, Instant};

const AUTOSAVE_QUIET_NS: u64 = 3_000_000_000;
const AUTOSAVE_MAX_WAIT_NS: u64 = 10_000_000_000;
/// Longest wait while idle, so autosave deadlines and port changes are still checked.
const IDLE_WAIT_NS: u64 = 50_000_000;
/// Screen frames at most this often.
const FRAME_NS: u64 = 50_000_000;
/// A frame is only drawn when the next tick is at least this far away.
const FRAME_GAP_NS: u64 = 3_000_000;
/// How often the watcher lists ports. ALSA reuses port numbers, so a port that vanishes and
/// returns faster than this can go unnoticed; network sessions take seconds to come back.
const PORT_SCAN: Duration = Duration::from_millis(500);

type ControlMsg = ([u8; 3], usize);

enum Input {
    Control(ControlMsg),
    Key(KeyEvent),
}

/// Set by SIGTERM/SIGINT; the main loop then stops the transport and saves before exiting.
static QUIT: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
fn on_quit_signals() {
    unsafe extern "C" {
        fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
    }
    // Only an atomic store: anything more is not safe inside a signal handler.
    extern "C" fn quit(_: i32) {
        QUIT.store(true, Ordering::Relaxed);
    }
    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;
    unsafe {
        signal(SIGINT, quit);
        signal(SIGTERM, quit);
    }
}

#[cfg(not(unix))]
fn on_quit_signals() {}

fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> T {
    let data = std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    serde_json::from_slice(&data).unwrap_or_else(|e| panic!("bad file {}: {e}", path.display()))
}

fn port_names<T: midir::MidiIO>(io: &T) -> Vec<String> {
    io.ports().iter().filter_map(|p| io.port_name(p).ok()).collect()
}

/// Lists ports off the timing thread and reports the wanted wiring whenever it changes. A new
/// instrument list (the project's rig was edited) arrives on `rigs`.
fn spawn_watcher(profile: Profile, mut instruments: Vec<Instrument>, rigs: Receiver<Vec<Instrument>>, tx: SyncSender<Wiring>) {
    std::thread::spawn(move || {
        let (Ok(inp), Ok(out)) = (midir::MidiInput::new("seq-engine-scan"), midir::MidiOutput::new("seq-engine-scan"))
        else {
            eprintln!("port watcher: MIDI system unavailable");
            return;
        };
        let mut last: Option<Wiring> = None;
        loop {
            if let Some(r) = rigs.try_iter().last() {
                instruments = r;
                // Always report after a rig change: the main loop is waiting to reconnect.
                last = None;
            }
            let w = wiring(&port_names(&inp), &port_names(&out), &profile, &instruments);
            if last.as_ref() != Some(&w) {
                if tx.send(w.clone()).is_err() {
                    return;
                }
                last = Some(w);
            }
            std::thread::sleep(PORT_SCAN);
        }
    });
}

fn connect_input(name: &str, tx: SyncSender<Input>) -> Option<midir::MidiInputConnection<()>> {
    let inp = midir::MidiInput::new("seq-engine-in").ok()?;
    let port = inp.ports().into_iter().find(|p| inp.port_name(p).ok().as_deref() == Some(name))?;
    // Controller input arrives on midir's thread; a bounded, preallocated queue hands it over.
    inp.connect(&port, "seq-engine-in", move |_, m, _| {
        if m.len() <= 3 {
            let mut b = [0u8; 3];
            b[..m.len()].copy_from_slice(m);
            let _ = tx.try_send(Input::Control((b, m.len())));
        }
    }, ())
    .ok()
}

fn connect_output(client: &str, name: &str) -> Option<midir::MidiOutputConnection> {
    let out = midir::MidiOutput::new(client).ok()?;
    let port = out.ports().into_iter().find(|p| out.port_name(p).ok().as_deref() == Some(name))?;
    out.connect(&port, client).ok()
}

/// Live connections, swapped by `apply` when the wiring changes.
struct Io {
    wiring: Wiring,
    outputs: Outputs,
    input: Option<midir::MidiInputConnection<()>>,
    feedback: Option<midir::MidiOutputConnection>,
}

impl Io {
    /// Reconnects the parts whose port changed. Returns true if the feedback port is new, so
    /// the caller resends the whole surface.
    fn apply(&mut self, w: Wiring, instruments: &[Instrument], in_tx: &SyncSender<Input>) -> bool {
        let label = |p: &Option<String>| p.clone().unwrap_or_else(|| "none".into());
        if w.outputs != self.wiring.outputs || w.channels != self.wiring.channels {
            let (outputs, warnings) = Outputs::open(instruments, &w.outputs);
            self.outputs = outputs;
            // Notes left hanging while the port was gone, or by a crash, stop here.
            self.outputs.all_notes_off();
            for warning in warnings {
                println!("warning: {warning}");
            }
            println!("outputs: {:?}", w.outputs);
        }
        if w.controller_in != self.wiring.controller_in {
            self.input = None; // close the old one before opening the same name again
            self.input = w.controller_in.as_deref().and_then(|n| connect_input(n, in_tx.clone()));
            println!("controller in: {}", label(&w.controller_in));
        }
        let new_feedback = w.feedback != self.wiring.feedback;
        if new_feedback {
            self.feedback = None;
            self.feedback = w.feedback.as_deref().and_then(|n| connect_output("seq-engine-fb", n));
            println!("controller feedback: {}", label(&w.feedback));
        }
        let refresh = (new_feedback || w.controller_in != self.wiring.controller_in) && self.feedback.is_some();
        self.wiring = w;
        refresh
    }
}

/// Newest wiring waiting in the queue, if any.
fn latest(rx: &Receiver<Wiring>) -> Option<Wiring> {
    rx.try_iter().last()
}

fn main() {
    let mut state_path = PathBuf::from("state.json");
    let mut library_dir: Option<PathBuf> = None;
    let mut routing_path = PathBuf::from("routing.json");
    let mut profile_path = PathBuf::from("../profiles/pcr32.json");
    let mut tty: Option<PathBuf> = None;
    let mut keyboard: Option<String> = None;
    let mut port = remote::PORT;
    let (mut seconds, mut print, mut stats) = (0u64, false, false);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--state" => state_path = args.next().expect("--state needs a path").into(),
            "--library" => library_dir = Some(args.next().expect("--library needs a directory").into()),
            "--routing" => routing_path = args.next().expect("--routing needs a path").into(),
            "--profile" => profile_path = args.next().expect("--profile needs a path").into(),
            "--port" => port = args.next().and_then(|s| s.parse().ok()).expect("--port needs a number"),
            "--tty" => tty = Some(args.next().expect("--tty needs a path").into()),
            "--keyboard" => keyboard = Some(args.next().expect("--keyboard needs auto or a path")),
            "--seconds" => seconds = args.next().and_then(|s| s.parse().ok()).expect("--seconds needs a number"),
            "--print" => print = true,
            "--stats" => stats = true,
            other => panic!("unknown argument {other}"),
        }
    }

    on_quit_signals();
    let routing: Routing = read_json(&routing_path);
    let profile: Profile = read_json(&profile_path);
    profile.validate().unwrap_or_else(|e| panic!("profile {}: {e}", profile_path.display()));
    let (mut state, outcome) = load(&state_path, &routing.names());
    println!("state {}: {:?}", state_path.display(), outcome);
    // The routing file is the default rig for projects that have none yet.
    if state.project.instruments.is_empty() {
        state.project.instruments = routing.instruments.clone();
        println!("instruments from {}", routing_path.display());
    }
    let library_dir = library_dir.unwrap_or_else(|| state_path.with_file_name("library"));
    if let Err(e) = std::fs::create_dir_all(&library_dir) {
        eprintln!("library {}: {e}", library_dir.display());
    }
    let library = Library::load(&library_dir);
    println!("library {}: {} templates", library_dir.display(), library.items.len());

    let (in_tx, in_rx) = sync_channel::<Input>(256);
    let (key_tx, key_rx) = sync_channel::<KeyEvent>(256);
    let (wiring_tx, wiring_rx) = sync_channel::<Wiring>(4);
    let (rig_tx, rig_rx) = sync_channel::<Vec<Instrument>>(4);
    spawn_watcher(profile.clone(), state.project.instruments.clone(), rig_rx, wiring_tx);

    // Keys come from their own threads; forward them into the one input queue.
    {
        let tx = in_tx.clone();
        std::thread::spawn(move || {
            for k in key_rx {
                if tx.send(Input::Key(k)).is_err() {
                    return;
                }
            }
        });
    }
    let mut display = Display::new();
    match remote::serve(port, key_tx.clone(), &mut display) {
        Ok(()) => println!("viewer port {port}"),
        Err(e) => eprintln!("viewer port {port}: {e}"),
    }
    if let Some(t) = &tty {
        match seq_engine::console::open_tty(t) {
            Ok(sink) => display.add_sink(sink),
            Err(e) => eprintln!("console {}: {e}", t.display()),
        }
    }
    if let Some(k) = keyboard {
        let path = if k == "auto" { seq_engine::console::find_keyboard() } else { Some(PathBuf::from(k)) };
        match path {
            Some(p) => match seq_engine::console::read_keyboard(p.clone(), key_tx.clone()) {
                Ok(()) => println!("keyboard {}", p.display()),
                Err(e) => eprintln!("keyboard {}: {e}", p.display()),
            },
            None => println!("warning: no keyboard found"),
        }
    }
    drop(key_tx);

    // Saving happens off the timing thread: an SD card flush can take tens of milliseconds.
    let (save_tx, save_rx) = sync_channel::<(PathBuf, Vec<u8>)>(8);
    let saver = std::thread::spawn(move || {
        for (path, data) in save_rx {
            if let Err(e) = save_bytes(&path, &data) {
                eprintln!("save {} failed: {e}", path.display());
            }
        }
    });

    // Every field starts disconnected, so the first wiring report connects all that exists.
    let mut io = Io {
        wiring: Wiring::default(),
        outputs: Outputs::none(),
        input: None,
        feedback: None,
    };
    let first = wiring_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let mut rig = state.project.instruments.clone();
    let ports_now = first.available.clone();
    let mut needs_refresh = io.apply(first, &rig, &in_tx);
    if io.wiring.controller_in.is_none() {
        println!("warning: no controller input matching '{}' yet; waiting for it", profile.port);
    }

    let t0 = Instant::now();
    let now = || t0.elapsed().as_nanos() as u64;
    let seq = Sequencer::new(state.project.tempo_milli());
    let mut app = App::new(state, seq, library);
    app.ports = ports_now;
    let mut screen = Screen::default();
    let mut last_frame = 0u64;
    let mut mirror = Mirror::default();
    let mut autosave = Autosave::new(AUTOSAVE_QUIET_NS, AUTOSAVE_MAX_WAIT_NS);
    let (mut sent, mut worst_late_ns) = (0u64, 0u64);
    let (mut frames, mut worst_frame_ns) = (0u64, 0u64);
    // Per 10 s window, for --stats.
    let (mut win_start, mut win_late, mut win_frame) = (0u64, 0u64, 0u64);
    let end = if seconds == 0 { u64::MAX } else { seconds * 1_000_000_000 };
    let snapshot = |app: &App| serde_json::to_vec(&app.state()).unwrap_or_default();

    while now() < end && !QUIT.load(Ordering::Relaxed) {
        if app.project.instruments != rig {
            rig = app.project.instruments.clone();
            // Instrument numbers may have moved: stay silent until the outputs are reopened
            // for the new list, rather than play to the wrong channel.
            io.outputs.all_notes_off();
            io.outputs = Outputs::none();
            io.wiring.outputs.clear();
            io.wiring.channels.clear();
            if rig_tx.try_send(rig.clone()).is_err() {
                eprintln!("rig change not passed to the port watcher");
            }
        }
        if let Some(w) = latest(&wiring_rx) {
            app.ports = w.available.clone();
            needs_refresh |= io.apply(w, &rig, &in_tx);
        }
        // Built per pass so `io` can be reconnected between passes.
        let Io { outputs, feedback, .. } = &mut io;
        let mut emit = |at: u64, e: Event| {
            let late = now().saturating_sub(at);
            worst_late_ns = worst_late_ns.max(late);
            win_late = win_late.max(late);
            outputs.send(e);
            sent += 1;
            if print && e != Event::Clock {
                println!("{:>9.3} ms  {:?}", at as f64 / 1e6, e);
            }
        };
        if needs_refresh {
            mirror.forget();
            needs_refresh = false;
        }
        let mut fb = |f: Feedback| {
            if let Some(c) = feedback.as_mut() {
                let msg = profile.encode(f);
                if mirror.differs(msg) {
                    if c.send(&msg).is_ok() {
                        mirror.sent(msg);
                    }
                }
            }
        };

        // Wait for input or the next tick, whichever comes first.
        let n = now();
        let deadline = app.seq.next_due().unwrap_or(u64::MAX).min(n + IDLE_WAIT_NS).min(end);
        match in_rx.recv_timeout(Duration::from_nanos(deadline.saturating_sub(n))) {
            Ok(Input::Control((msg, len))) => {
                if let Some(c) = profile.decode(&msg[..len]) {
                    if print {
                        println!("{:>9.3} ms  control {:?}", now() as f64 / 1e6, c);
                    }
                    app.control(c, now(), &mut emit, &mut fb);
                }
            }
            Ok(Input::Key(k)) => app.key(k, now(), &mut emit),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => unreachable!("main holds a sender"),
        }
        app.seq.advance(now(), &app.project, &mut emit);
        if app.dirty {
            autosave.mark_dirty(now());
            app.dirty = false;
        }
        for w in app.writes.drain(..) {
            if save_tx.try_send(w).is_err() {
                eprintln!("library write dropped: saver busy");
            }
        }

        // Draw between ticks, never right before one.
        let n = now();
        let gap_ok = app.seq.next_due().is_none_or(|d| d.saturating_sub(n) >= FRAME_GAP_NS);
        if n.saturating_sub(last_frame) >= FRAME_NS && gap_ok {
            if display.need_full.swap(false, Ordering::Relaxed) {
                screen.force_full();
            }
            app.render(n, &mut screen);
            // The controller follows the same state as the screen: only changes go out.
            app.refresh(now(), &mut fb);
            let mut frame = Vec::with_capacity(512);
            screen.diff(&mut frame);
            if !frame.is_empty() {
                display.send(frame);
            }
            last_frame = n;
            frames += 1;
            worst_frame_ns = worst_frame_ns.max(now() - n);
            win_frame = win_frame.max(now() - n);
        }
        if stats && now() - win_start >= 10_000_000_000 {
            println!("stats: worst lateness {:.3} ms, slowest frame {:.3} ms", win_late as f64 / 1e6, win_frame as f64 / 1e6);
            (win_start, win_late, win_frame) = (now(), 0, 0);
        }

        if autosave.due(now()) {
            match save_tx.try_send((state_path.clone(), snapshot(&app))) {
                Ok(()) => autosave.saved(),
                Err(TrySendError::Full(_)) => {} // saver busy: retry next pass
                Err(TrySendError::Disconnected(_)) => eprintln!("saver thread gone"),
            }
        }
    }

    app.seq.pause(now(), &mut |at, e| {
        worst_late_ns = worst_late_ns.max(now().saturating_sub(at));
        io.outputs.send(e);
        sent += 1;
    });
    println!("events sent: {sent}, worst lateness: {:.3} ms", worst_late_ns as f64 / 1e6);
    println!("frames: {frames}, slowest frame: {:.3} ms", worst_frame_ns as f64 / 1e6);
    let _ = save_tx.send((state_path.clone(), snapshot(&app)));
    drop(save_tx);
    let _ = saver.join();
}

