# MIDI Sequencer — Design Document

**Version:** 1.13
**Stage:** Build, opened by the owner on 2026-12-10 (Milestone 4: per-project routing with a routing screen and rigs, loop groups with choke, `^`/Esc/Tab rules). Earlier: discussion 2026-12-10, build 2026-12-10 (Milestone 3), discussion 2026-12-10, build 2026-12-10 (Milestone 2), discussion 2026-11-18 to 2026-12-10.

## 1. Big picture

A home-built MIDI step sequencer running on a Raspberry Pi.

### 1.1 Target setup (later)
- Pi acts as USB host for any number of class-compliant USB-MIDI synths and controllers.
- Possible later outputs: serial (DIN) MIDI, and CV/Gate through a DAC (assumed "DAC"; to confirm).

### 1.2 Build-stage setup (now)
- No hardware synths yet. All instruments are VST plugins hosted on a laptop.
- MIDI over the network is therefore required from day one.
- Control surface: Behringer BCR32 (SKU 0715-AAW). It is not available yet.
  - 32 rotary encoders (one per step), 4 track-select buttons, controller/sequencer mode toggle, parameter display.
  - USB-C (data + power), separate USB-C power, MIDI In, MIDI Out A, MIDI Out B/Thru (DIN).
  - Analogue sync in/out, 4x CV out (1 V/oct, 0 to +10 V), 4x gate out (5 V or 10 V), 2 footswitch inputs.
  - Controller mode sends CC/NRPN; Learn mode available. Built-in 4-track step sequencer in the other mode.
  - Controls (Behringer open-source repo + community docs, manual V2.0 2026-04-06, firmware 1.0.3):
    - 32 push encoders E25–E56, 4 rows x 8, each with a 15-LED ring (12 ring styles). Plus a SEL encoder for menus.
    - B1 mode; B5–B20: 16 parameter buttons in 2 rows of 8 (ZAQ labels: PITCH, VELOCITY, MUTE, DELAY, LENGTH,
      CTRL α, CTRL β, WAVE GEN, CHORD, STEP SKIP, SEQ START, SEQ LENGTH, SEQ OFFSET, CLK DIV, SHUFFLE, DIRECTION).
    - B21–B24: track select T1–T4. B59–B68: global, exit, store, load, page -/+, rec, mixer, reset, start/stop.
    - Keys are partly RGB, partly single colour. OLED 128 x 32 mono.
  - Controller (CTRL) mode: assignable are B5–B24, all 32 encoders (turn and push), B65–B68, both footswitches.
    Encoder modes: absolute, 14-bit, relative (3 variants), inc/dec. Button modes: toggle on/off, increment.
    Messages: CC, NRPN, PC, note (buttons), pitch bend (encoders), aftertouch, MMC. 64 presets.
  - USB-MIDI ports: "BCR-32 CTRL" and "BCR-32 ZAQ". Class compliant.
  - Unknown: whether LED rings and button LEDs follow incoming MIDI (feedback from the Pi).
  - Firmware: Behringer published schematic, MCU docs and demo firmware (AGPL-3.0, GD32F405, flashable over USB).
    Custom firmware is a later fallback if CTRL mode falls short.
  - Sources: github.com/MusicTribeOpenSource/0715-AAW, github.com/UniversalSyntropy/bcr32.
- Stand-in: **PCR32**, a native Android app that roughly emulates the BCR32 (see Decisions).

## 2. Open questions
- Confirm "DCA" means DAC for CV output.

## 3. Intent beyond the BCR32 sequencer
The feature set is open-ended on purpose. Finding the workflow is a long creative process.
Known directions:
- Organizing pre-sequenced material.
- Live manipulation during playback.
- Refining sequences: scales and modes, rhythmic additions, generative manipulation.
- Step data as lanes with parameter locks (direction agreed 2026-11-18, not scheduled):
  - A loop is a grid: steps x lanes. Pitch, velocity, gate and probability are lanes, and so are
    sound parameters (CC, NRPN, pitch bend). One rule for all.
  - Each cell (one step in one lane) is either locked with its own value or empty and uses the
    lane's default. Changing the default moves every empty cell; locked cells keep their value.
    Clearing a cell means "follow the default again". Stored sparsely, only the locks.
  - A lock reverts at the next step's start (before that step's note), only if that step has no
    lock in the lane, and only if the value actually changes. MIDI keeps the last value, so
    without the revert one lock would change the sound for good.
  - Continuous automation lanes run alongside. Where a lock and a curve target the same
    parameter, the lock wins for its step, then the curve resumes from its current value.
  - Wire order at the same instant: notes, then locks, then curve points. Curve points may be
    thinned when the wire is busy, never sent late. Slides and curves send at tick rate.
  - Open: curves per pattern, or spanning several patterns (long builds).
- Harmony (direction agreed 2026-11-18, not scheduled; the owner is not a trained musician):
  - Default pitch entry by scale degree. A step stores a degree, so changing scale or root
    re-harmonises the whole pattern. Scales stored as 12-bit masks; a mode is a rotation.
  - An accidental lane (-1, 0, +1 semitone) moves single steps out of the scale. Played pitch =
    degree's pitch + accidental + transpose. It is relative: after a key change a step stays
    "a semitone above degree n". Where the scale has a semitone step, +1 lands on a scale note.
  - A raw MIDI note mode stays available as a switch, for typing exact pitches.
  - Scale switch with a different note count (agreed 2026-12-10): each pattern remembers its
    home scale, the scale it was programmed in. On playback a degree is turned into a pitch in
    the home scale, then snapped to the nearest note of the scale now playing. Example: D minor
    degrees 1 3 5 6 7 (D F A B♭ C) in D minor pentatonic play D F A A C. Non-destructive.
    Open: which way a note snaps when two scale notes are equally near.
  - Octave is stored per step separately from the degree. In step mode it is the pitch
    parameter's second axis (Home/End), so it needs no F-key of its own.
  - Owner likes: a harmonic density control in the style of Mutable Instruments Marbles STEPS
    (from chromatic, remove notes until only the scale, then only its strongest degrees), and
    keyboard transpose (hold a key to transpose the running sequence live).
- Modulation (direction agreed 2026-12-10, not scheduled):
  - The loop list gets a Mod screen for the selected loop. It lists the loop's lanes (pitch,
    velocity, length, drum, each CC lane); a selected lane gets an LFO-style modulator.
  - Rate in beats (tempo-synced) or Hz (free). Shapes: the usual (sine, triangle, saw up and
    down, square) plus random sample & hold. Depth -1..+1 of the lane's range. Offset.
    Retrigger: off, step, or loop start. "Step" restarts only on steps that are on (play a
    note); off steps leave the modulator running.
  - Played value = the step's own value plus the modulator. On pitch it moves degrees, so the
    result stays in the scale.
  - Note lanes (pitch, velocity, length, drum) read the modulator when a step plays. CC lanes
    stream it continuously between steps. Stepped behaviour comes from retrigger "step".
  - Random sample & hold is seeded: it repeats the same values every pass until reseeded.
  - System event lane (agreed 2026-12-10): each loop gets a lane whose steps hold internal
    events from a list. First event: "reseed mod". Placed on step 1 it re-rolls every pass,
    which gives full randomness. Reseeding is also available by hand while composing.
    A reseed event names one target modulator, e.g. "reseed vel", "reseed cc74"; the others
    keep their values.
    In step mode F7 "Evt" is the event parameter. Its presets are generated from the loop's
    modulators ("reseed vel", "reseed cc74"); no value entry, nothing to store. A step can
    hold several events: a step key adds the selected event, holding Del removes only the
    selected event from the step.
    Manual: with F7 selected, Return fires the selected event at once (e.g. re-roll until the
    result is good).
    Open: further events.
- Swing (direction agreed 2026-12-10, basic only): each pattern has a swing amount for all its
  loops; a loop can override it (override off by default). Set in the pattern screen (pattern
  amount) and for the selected loop (override). Swing delays every second step (16ths).
  Amount (agreed 2026-12-10): 50 % (straight) to 75 %, the share of a step pair the first
  step takes.
- Ratchets (agreed 2026-12-10): a step parameter (F8 in step mode). The F-key cycles the
  number of hits; Home cycles the velocity ramp (none, up, down, random); End cycles the pitch
  ramp (none, up, down). No ratchet chance: chance comes later for all steps.
  Details (agreed 2026-12-10): hit counts 1, 2, 3, 4, 6, 8. The pitch ramp moves one scale
  degree per hit. The ramps are a fixed set made in code; more ramps are added in code when
  needed, with no interface to edit them.
- Routing and MIDI channels (agreed 2026-12-10): loops keep sending to named instruments
  (name, port, channel). The instrument list gets a full routing screen, reached from the
  project screen, instead of editing the routing file by hand.
  Stored per project. A rig (a whole instrument list) can be stored in the library and
  opened into another project. Opening a rig replaces the project's instrument list. Loops
  whose instrument name is not in the new list stay silent until the rig is fixed.
- Drum loops (agreed 2026-12-10): a dedicated loop type. One drum loop holds several voices
  (kick, snare, hats...), each a row of steps, all sent to the loop's one instrument. Chosen
  over separate loops per voice for the overview of the whole kit and voices that can
  interact (e.g. choke). Each voice has the full set of step parameters and modulators, and
  can be routed to its own instrument, and has its own length.
  So a voice is an ordinary loop, and a drum loop is a loop group: ordinary loops with an
  extended interface (an overview of all voices) and links between them (e.g. choke).
  Groups work for any loops (chord voices, a bass with its accent loop); drums are the first
  use. The group overview is the step editor with each voice shrunk to one row (2 characters
  per step); keys, F-keys, drawers and Home/End work on the selected voice.
  Voice selection: F9 is the voice stack (first press opens the voice drawer, further
  presses cycle); Up/Down also move between voices. Key assignments get reordered and
  cleaned up later, once more features are in.
  Building a group: in the loop list you add a group as its own entry, then add voices inside
  it.
  Choke: each voice can have a choke group number. When a voice plays, the engine sends a
  note-off to any other voice of the same group with the same number that is still sounding.
- Tab (agreed 2026-12-10): system-wide switch between more and less detail. Step mode's
  4 x 8 / 2 x 16 switch is the first case; in a loop group it switches between the overview
  and the selected voice's full step editor.
- `^` (agreed 2026-12-10): always "enter edit" for the selected element, on every screen. The
  managers' F8 edit goes away, freeing F8. `^` only enters: Esc alone leaves every editor,
  step mode included (replaces "`^` exits step mode" below; Esc still closes an open drawer
  first).
- Screen emulator for Windows (agreed 2026-12-10, built 2026-12-10, see 6b): a window that shows the engine's
  screen as the planned Pi monitor would, connected like `seq-remote` and sending keys the
  same way. Settings: target resolution and diagonal (default 1024 x 768, 9.7"), and the
  diagonal of the PC screen it runs on (default 14", Lenovo T480s; its pixel resolution is
  read from Windows). Two views: true pixels (1024 x 768 window, 85 x 32 cells of 12 x 24
  pixels, the 80 x 24 screen top-left as on the Pi console) and real size (scaled to the
  panel's physical size, about 197 x 148 mm at 9.7"). Consolas stands in for Terminus. No
  new libraries: Win32 drawing directly, as `seq-remote` does. Must ignore Windows display
  scaling so the sizes hold.
- Parameter dimensions rule (agreed 2026-12-10): the F-key cycles a parameter's primary
  value. With one additional dimension, Home and End step it down and up (pitch: octave;
  CC: mode). With two additional dimensions, Home cycles the first and End the second
  (ratchet: velocity ramp, pitch ramp). The built Milestone 2 behaviour already fits.
  Implementation: each parameter declares its additional dimensions, and the key handling
  follows from their count. No per-parameter special cases or flags.
- Structure and naming (agreed 2026-11-19/20):
  - **Loop:** a run of steps with its own step counter, length and destination (synth on a
    MIDI port and channel). Any type: notes, drums, continuous modulation, and so on.
  - **Pattern:** the basic stored element. Holds its loops directly, any number and any type,
    added and removed freely. Pattern a4 may hold bass, drums and a sampler; f2 only a drone,
    percussion and a modulation loop. Loops have no slots of their own.
  - **Chain:** an ordered list of pattern slots, e.g. f3 f2 a4 b3. Chains are stored in
    project slots of their own; a song refers to chain slots, so a chain used twice is one
    chain and an edit changes both uses.
  - **Song:** a stored arrangement played once from start to end: a sequence of chains, e.g.
    verse chain, chorus chain, verse chain. Holds the playing scale. Open: what each entry
    holds beyond a chain (repeat count, mutes, tempo, transpose).
  - **Project:** holds the slots and the structure (songs, chains) that refers to them.
  - **Slot principle (agreed 2026-12-10):** one rule for every level. Songs, chains and
    patterns each live in numbered project slots. A parent refers to its children's slots:
    the project's song sequence to song slots, a song to chain slots, a chain to pattern slots.
    The pattern is the last level with slots; its loops stay inside it.
  - **Repeat:** the playback setting that starts again from the beginning (not "loop").
  - "Track" is not a design term. It survives only as the BCR32 button labels T1–T4, which
    pick the loop the encoders edit.
  - Other sequencers differ: Hapax and Cirklon call a loop a pattern; Ableton calls it a clip
    and calls a pattern a scene.
- Slots, editors and library (agreed 2026-11-20):
  - Each editor (pattern editor, loop step editor) works on a scratch buffer. Nothing in the
    buffer is part of the project until stored.
  - **Store** writes the pattern editor's buffer into a numbered project slot, e.g. f3.
    Structure refers to slots, so two chains can both list f3. Editing f3 changes every use
    inside the project.
  - Nothing is shared across projects. The global library holds templates, which are copies.
  - **Make template** copies the element being edited, with everything below it, into the
    library. A pattern template carries its loops.
  - **Select template** fills the current editor's buffer with a copy. The editor sets the
    level: the pattern editor offers patterns (with their loops), the loop editor offers loops,
    including loops inside pattern templates.
  - Template and copy are independent afterwards; fixing one does not change the other.
  - At a pattern change, loops of the old pattern stop (sounding notes get note-off) and loops
    of the new pattern start.
  - Pattern length is a pattern parameter, in steps, separate from its loops' lengths
    (agreed 2026-12-10). When it is reached the chain advances. Shorter loops wrap within
    the pattern; a loop longer than the pattern is cut off.
- Main control surface (direction agreed 2026-12-10, not scheduled):
  - Screen and computer keyboard on the Pi are the main interface. The keyboard manages,
    navigates, selects, loads and stores. The BCR32 sets the musical values.
  - Text-only look, on the real Linux console (no desktop), drawn with a terminal UI library
    (ratatui). Only changed characters are redrawn, which keeps load off the shared core.
  - The same UI runs over SSH from the laptop, so it is usable before the Pi has a screen.
  - Owner's requirement: redraw single characters in 16 colours. The 16 palette entries can
    be set to any RGB values.
  - Console limits to confirm on the Pi: background may be limited to 8 colours; a 512-glyph
    font may cut foreground to 8. A self-drawn fake text screen is the fallback if this bites.
  - The Zero W has one USB data port: keyboard plus BCR32 needs a USB hub.
  - Keys are read as press and release with timestamps (Linux input devices on the Pi), by
    physical position, so the layout and the QWERTZ `^` dead key do not matter.
  - F-keys are soft keys: their function depends on the current screen, which shows their labels.
  - Screens (agreed 2026-12-10), navigated from a home screen, one per structure level:
    - Project: settings and the song sequence.
    - Song: settings, including the scale, and its chain sequence.
    - Chain: the pattern sequence.
    - Pattern: the loop arrangement.
    - Loop: entered from the pattern; `^` opens the step editor.
  - Navigation (agreed 2026-12-10): F-keys go one level deeper, Esc one level higher (an open
    drawer closes first).
  - Home screen: F12 switches composing/performance mode. F1 opens the pattern manager.
  - Pattern manager: an 8 x 8 grid of the project's 64 pattern slots, selected with the
    cursor keys. F-keys act on the selected slot:
    - F1 store: writes the pattern editor's buffer into the slot. Name it (max 9 characters),
      Return stores.
    - F2 copy.
    - F3 paste, with rename. Automatic rename counts up a number in the last characters;
      the name can also be typed by hand.
    - F4 append the slot to the parent element in focus (a pattern to the chain in focus).
    - F5 focus: puts the slot's element in focus. Exactly one element of each class (song,
      chain, pattern) is in focus at any time.
    - F6 store in library (make template).
    - F7 open from library: a library page with tree navigation; the element selected there
      is copied into the selected grid slot.
  - Chain manager and song manager work the same way, each an 8 x 8 grid of its own slots.
    F4 appends a chain to the song in focus, a song to the project's song sequence.
    Open: home-screen keys for the chain and song managers.
  - Pages (agreed 2026-12-10): each manager is a book of 8 x 8 pages, as many as needed.
    Pages are added and deleted by hand. The main page always exists and cannot be deleted.
    A slot address is page plus slot.
  - Opening a parent from the library (a chain or song) adds its children's pages to the
    child books, e.g. a chain brings its pattern pages into the pattern book. The imported
    parent refers to those pages.
  - Slots on any page are never reordered.
  - Deleting a page is refused while any element refers to one of its slots. The screen lists
    the blocking elements so they can be cleared by hand.
  - The playing scale is set per song.
  - Transport (agreed 2026-12-10): play, pause, stop (returns to the cue), set position, set cue.
    Transport keys are always active, except while typing (value entry and similar).
    - Space = play/pause.
    - Ö / Ä = move the position to the previous / next pattern in the song; holding the key
      accelerates.
    - `-` = set cue at the position.
    - `.` = jump to cue. Keeps playing when playing, stays paused when paused.
    - Stop = pause, then jump to cue (Space, then `.`); no key of its own.
    - These keys sit outside the step-key block, so transport also works in step mode. The
      arrow keys are free for cursors on grid screens. No jump-to-song-start key.
    - A jump while playing happens at once in composing mode and at the end of the current
      pattern in performance mode.
  - Composing mode and performance mode (named 2026-12-10). Switched on the home screen.
    For the proof of concept only the jump timing differs. Open: what else differs later.
  - Step mode (agreed 2026-12-10): `^` enters it and `^` exits it. It edits the loop selected
    before entering; to edit another loop, exit, select it, enter again. Loops are at most
    32 steps for now. Parked for a later version: 64 steps, and how step mode reaches 33–64
    (e.g. Page Up/Down); the design must not block it. The 4 x 8 key block maps to
    steps 1–32, like the BCR32 encoders: `1–8`, `Q–I`, `A–K`, `Y–,` (QWERTZ labels).
    - An F-key selects a step parameter (a lane).
    - Pressing the same F-key again cycles through a small set of preset values for it.
    - A step key writes the selected preset value into that step. Keys act on press.
    - Each parameter remembers its selected preset when you switch away and back.
    - Parameters include on/off, length, pitch, velocity and drum (the pitch that picks a
      drum sound); more to follow.
    - On/off has no presets (owner, 2026-12-10): a step key toggles the step. F1 selects it,
      pressing F1 again does nothing, and Return offers no value entry.
    - Return opens value entry: type an exact value. Return again stores it as a new preset of
      the current parameter, globally (available everywhere).
    - Shift+Return is reserved for storing a preset locally. No function yet; open what
      "local" means (loop, pattern or project).
    - Pitch takes scale degrees (presets and typed values), so key changes move it. Only
      degrees that exist in the pattern's home scale are accepted (1–5 in a pentatonic scale,
      up to 12 in chromatic). Drum takes fixed notes, typed as a MIDI number or a note name
      (e.g. d2).
    - Keys 9 and 0 stay plain digits for value entry (no octave shortcut).
    - Every CC has its own lane. A preset typed as "cc vvv" (controller number, then value)
      writes that value into CC cc's lane when a step key is hit.
    - Second preset axis: the F-key cycles a parameter's presets; Home (Pos1) and End cycle a
      second axis, defined per parameter. Pitch: the octave. CC: the mode. Lock = value for
      that step only, reverting at the next step. Constant = sets the lane's default, so it
      holds across the loop wherever there is no lock. Latch = value starts at that step and
      stays until the next step with a value in that lane (no revert).
      Parked for loop parameters: whether a latch carries over the loop end or reverts to the
      default at step 1.
      The selection is the pair of both axes.
    - Backspace deletes the preset at the cursor.
    - Screen: the 32 steps fill the upper part, showing the current parameter's value per
      step. Layout 4 x 8 (mirrors the keys) or 2 x 16, selectable.
    - Bottom line: the F-key parameter names. Line above it: each parameter's current
      selection (preset and second-axis value), always visible, so it is clear what a step
      key will write.
    - An F-key opens a drawer with that parameter's presets, which unfolds upward and draws
      over whatever is there. The F-key again and Home/End select inside it. Esc or a timeout
      closes it; the selection stays. Open: timeout length.
    - BCR32 in step mode: encoder n changes step n's value in the current parameter; the
      screen updates live. The BCR32 is mainly a hands-on helper for setting values.
      Open: how a turn uses the second axis (CC mode, pitch octave).
    - Clearing: hold Del and hit step keys. Each step hit loses its value in the current
      parameter only and follows the default again. Releasing Del restores the selected preset.
    - Open: octave numbering for note names (C3 = 60 or C4 = 60).
    - Long press dropped for now.
  - Development runs the engine on the Pi. The laptop drives it through a small remote client
    in one window: it sends key presses and releases to the Pi and shows the screen the Pi
    sends back, over one network connection. The engine treats remote and local keys alike.

Consequence: the core must make new ideas cheap to try. Extensibility is a first-class requirement.

## 4. Decisions
- **Order of work:** Rig first: solid, working, ready for the future. Artistic and workflow decisions come later.
  Deferred until then: whether live manipulation is non-destructive or can commit into the pattern.
- **Hardware path:** Prototype on the existing Pi Zero W (ARMv6, 32-bit, Wi-Fi only, 1 USB data port).
  Move to a stronger board (Pi 4/5) later. Constraints that follow:
  - Toolchain and dependencies must support ARMv6 / 32-bit, and also build for 64-bit ARM.
  - Timing figures measured on the Zero over Wi-Fi do not count as final; timing is re-validated on the target board.
  - A spare Zero W is used; no other project is affected.
  - Board prices are high; the upgrade waits until the prototype proves what the target needs.
- **Role split:** The BCR32 runs in controller mode only. Its built-in sequencer is not used.
  The Pi holds all sequencing logic: everything the BCR32 sequencer does, built new, plus much more.

- **Roles:** Owner directs; Claude writes the code.
- **Engine language:** Rust (confirmed 2026-11-18).
  - Targets: `arm-unknown-linux-gnueabihf` (Zero W, ARMv6) now, `aarch64-unknown-linux-gnu` (Pi 4/5) later. Same source.
  - Built on the workstation by cross-compiling (`cargo zigbuild`, target glibc 2.41, against the Pi's
    libasound with `_TIME_BITS=64`); the Zero is too slow to compile on. Engine runs on the Zero W
    since 2026-11-18; worst lateness 1.7 ms idle.
  - Threaded from day one: clock on its own thread. On the Zero all threads share one core.
    On the Pi 5 the clock thread gets pinned to a reserved core. That is configuration, not new code.

- **Network MIDI:** RTP-MIDI (confirmed). Laptop: rtpMIDI driver. Pi: `rtpmidid` daemon.
  The engine only talks to local ALSA MIDI ports; USB, network and later DIN look the same to it.
  `rtpmidid` v26.01 verified on the Zero W (2026-11-18): built from source on the Pi (67 min), needs
  `pi/rtpmidid-v26.01-32bit-formatter.patch` and `pi/rtpmidid-v26.01-ck-timeout.patch` (accepted
  sessions without clock sync are dropped after 30 s; upstream's 60 s timer was lost whenever a
  session moved inside the server's vector, so vanished clients stayed forever).
  Built binary kept in `pi/bin/rtpmidid-v26.01-armv6` (both patches; needs `libavahi-client3`), so a
  fresh card does not need the 67-minute build. Config `pi/rtpmidid.ini`: listener "seqpi" for PCR32,
  laptop connected by IP as ALSA port "Laptop".
- **Laptop VST host:** Cantabile Lite (decided). Fallback: Carla. Free-edition limits still to check.

- **PCR32 (phone controller):** Native Android app, full screen, speaks RTP-MIDI to the Pi over the LAN.
  - Sends what the BCR32 sends in controller mode; the engine cannot tell them apart.
  - Bidirectional: the Pi sends values back for encoder rings and display.
  - Own small RTP-MIDI client (Android has no built-in network MIDI). Kotlin by default.
  - No web server, DNS, certificates or Tailscale. Updates by installing a new APK.
  - Built on the workstation; only the owner can test it on the phone.
- **Laptop:** any laptop on the same LAN as the Pi.
- **OSC:** Not for PCR32; PCR32 speaks MIDI only, like the BCR32. Engine control input is built so an
  OSC input can be added later (richer views: grid, names, text) without touching the core.

- **Clock:** The Pi is the only clock master for now and sends MIDI clock to all outputs.
  The engine reads time from a swappable clock source, so following an external clock
  (MIDI clock or analogue sync) can be added later without touching the sequencing code.

- **Power-cut safety:** Power can be lost at any moment (live on stage). The OS runs from a
  read-only root filesystem. Patterns and settings live on a separate data partition; every save
  writes a new file and atomically renames it over the old one. A cut leaves old or new, never half.
  Card layout (seqpi, Pi OS Lite 32-bit trixie, set up 2026-11-18): p1 boot 512 MiB, p2 root
  6 GiB read-only, p3 `/data` (label `seqdata`, ext4, rest of the card, writable).
  - Root runs under overlayroot (`overlayroot=tmpfs:recurse=0` in `cmdline.txt`). `recurse=0`
    is required: the default also overlays `/data`, and saves would vanish on reboot.
  - To make root writable for maintenance, copy `cmdline.txt.rw` over `cmdline.txt` on the boot
    partition and reboot. raspi-config cannot switch it off because of the `:recurse=0` suffix.
  - Off: cloud-init, the swap file (zram only, `/etc/rpi/swap.conf.d/90-seq.conf`), apt and
    man-db timers. Journal in RAM, at most 16 MB.
  - Fresh card: remove ` resize` from `cmdline.txt` before first boot so root stays small, then
    grow p2 to 6 GiB online and create p3.
  - Boot to services running: 1 min 51 s, of which NetworkManager takes 63 s.
- **Autosave and resume:** A few seconds after the last edit, the engine saves its full state.
  After a power cut it boots back to exactly that state, transport stopped, ready to play.
  At most the last few seconds of tweaks are lost.
- **Deploy:** `scripts/deploy-pi.sh` cross-compiles, copies the engine to the Pi over SSH (same LAN),
  keeps the previous binary as `seq-engine.prev`, installs config and units from `pi/`, restarts.
  Engine, routing, profiles, rtpmidid config and state all live in `/data/seq`, so deploys work
  with root read-only. Each file is uploaded next to its target and renamed into place.
  The units sit on root: the script updates them only when they changed, and refuses while
  root is read-only.
  `scripts/deploy-pi.sh --rollback` swaps the previous binary back.
  Services `rtpmidid` and `seq-engine` (systemd, user flo) start at boot and restart 1 s after a
  crash. On SIGTERM the engine sends MIDI Stop, releases notes and saves before it exits.
  Ports that vanish and return (phone, laptop, later USB) are reconnected at runtime.
- **Development on Windows:** The engine also runs on the Windows workstation for development and tests.
  - Sequencing core is plain Rust with no OS calls; automated tests run here, timing against a simulated clock.
  - MIDI through `midir` (ALSA on Linux, WinMM on Windows). Windows needs loopMIDI for virtual ports.
  - Linux-only parts (real-time priority, core pinning, systemd) sit behind a build switch.
  - The Pi confirms real timing, USB and network MIDI.
  - If Windows support starts to cost real effort, it is dropped.

- **Version control:** One git repository for everything (engine, PCR32, profiles, deploy scripts, this doc).
  Local now; a private GitHub remote is added later when the owner provides it.

## 5. Milestone 1: rig proven end to end (agreed 2026-11-18)
- 4 tracks x 32 steps (the BCR32 layout), looping at a set tempo.
- Turning a PCR32 encoder changes that step's note while it plays.
- Notes reach Cantabile on the laptop via RTP-MIDI and sound from a VST.
- Pull the Pi's plug, power up: the pattern is back.
- Out of scope: scales, rhythm additions, generative features, workflow.
- **Status 2026-11-18: all four items verified.** Power-cut test on the read-only card: tempo
  changed to 143 BPM plus one step, saved, plug pulled while playing. After 1 min 53 s the engine
  had the identical state file (checksum compared), the root marker was gone, the `/data` marker
  survived, `/data` mounted without recovery, and the owner confirmed PCR32 and playback.

## 6. Milestone 2: proof of concept (agreed 2026-12-10)
Builds the structure, screens and step editor of section 3, in this order:
1. Data model and saving: project, books of pages, slots for songs, chains and patterns,
   loops, lanes, global presets, and the library on `/data`. The Milestone 1 state is
   converted into pattern a1 with 4 loops.
2. Playback: song, chain, pattern, pattern length, loops with their own lengths; lanes on/off,
   length, pitch (degree and octave, home-scale snapping), velocity, drum, CC lanes with
   lock, latch and constant. Transport with cue and the mode-dependent jump timing.
3. Input layer: keys by physical position on the Pi, and the remote client on Windows.
4. Screens: home, the three managers with pages, library page, chain, song, pattern, loop,
   and step mode with drawers, value entry and presets.
5. Encoders: PCR32/BCR32 encoders set step values in step mode.

Defaults for parts not designed in discussion (owner approved 2026-12-10):
- Pattern screen: a list of loops; F-keys add and delete a loop, set its destination (an
  instrument from `routing.json`), its length, and the pattern length.
- Chain and song screens: a list of entries; Del removes an entry. The song screen sets the
  root and scale type: major, minor, dorian, major pentatonic, minor pentatonic, chromatic.
- Tempo is a project setting. A new project has one song, one chain and one pattern, in focus.
- Drawer timeout 2 s. Ties snap down. Note names use C3 = 60.
- Encoders change the step's value directly, one unit per click, not through presets. Pitch
  moves one degree per click and rolls into the next octave past the top degree. CC turns
  write in the selected mode.

Owner decisions during the build (2026-12-10):
- Compose mode only for now; F12 does nothing yet, and jumps happen at once.
- Pattern manager F8 edit opens the pattern's loop list: add a loop (with a name), delete it,
  select it to set its length. `^` opens the selected loop in the step editor.
Build assumptions (stated to the owner 2026-12-10, open to correction):
- Editing is live on the stored pattern; there is no separate buffer. F1 in a manager creates
  a new empty element in an empty slot, or renames a filled one.
- Space plays the pattern being edited (loop list, step mode) on repeat; elsewhere it plays
  the song in focus. At song end playback stops and returns to the cue.

Verification: automated tests on Windows, the engine on the Pi, MIDI output via the monitor
tool, screens rendered as text in tests. The owner verifies key feel, the real monitor and
sound.

**Status 2026-12-10: built and deployed; owner checks pending.**
- Key map as built. Home: F1/F2/F3 pattern/chain/song manager, F5 tempo. Managers: F1 new or
  rename, F2 copy, F3 paste, F4 append to focus, F5 focus, F6 store in library, F7 open from
  library, F8 edit, F9 add page, F10 delete page, arrows move, Page Up/Down change page, Del
  deletes the slot's element (refused while used, blockers listed). Loop list: F1 add, F2 or
  Del delete, F3 loop length, F4 destination (cycles routing instruments), F5 pattern length.
  Song screen: F1 root, F2 scale. Chain and song screens: Del removes an entry. Step mode:
  Tab switches 4 x 8 / 2 x 16.
- Choices made while building: the screen is drawn by a small own renderer (80 x 24, ASCII,
  16 colours) instead of ratatui. Library templates work at manager level only; loop-level
  templates are not built yet. A new CC lane's default is 64. A latch resets at loop start.
  A step's drum value replaces its pitch. Typed tempo accepts decimals.
- Remote client: `exchange/seq-remote.exe [host]`, default host 192.168.0.147, port 7700.
  Ctrl+Q quits. The terminal needs 80 x 24.
- Pi console and keyboard are coded (`--tty /dev/tty1 --keyboard auto`) but not enabled in
  the unit and not tested: no monitor or keyboard on the Pi yet, and the unit change needs a
  writable root.
- Verified: 48 automated tests on Windows. On the Pi: the Milestone 1 state was converted
  (kept as `state.m1.json`), the UI driven over the network with real key codes, notes and
  clock seen leaving the engine with `aseqdump`. Timing with the UI running: worst lateness
  1.0 to 4.0 ms per 10 s window; a frame costs about 1.1 ms to draw on the Zero.
- Owner confirmed 2026-12-10: the laptop plays the engine's notes.
- Not verified: the remote client's own key reading (needs a person at the keyboard), PCR32
  encoders in step mode on the phone.
- Follow-up candidate: real-time priority for the engine (unit change: CPUSchedulingPolicy or
  LimitRTPRIO) to bring lateness back towards the 1.7 ms of Milestone 1.

## 6a. Milestone 3: generative basics (build opened 2026-12-10)
Scope: parameter dimensions rule, ratchets, modulation with the event lane, swing, solid on
bars, real-time priority (all from section 3 and the Notes).

**Status 2026-12-10: built and deployed; owner checks pending.**
- Key map additions. Loop list: F6 Mod screen, F7 loop swing (typed 50..75, `-` follows the
  pattern), F8 pattern swing. Mod screen: Up/Down select a lane, F1 add or remove its
  modulator, F2 shape, F3 rate (typed: `4` or `0.25` = beats per cycle, `2hz` = Hz), F4
  depth and F5 offset (typed -1..1), F6 retrigger, F7 reseed. Step mode: F7 Evt, F8 Rtch.
- Choices made while building:
  - Rate in beats means the length of one cycle in beats.
  - Modulator span at depth 1: pitch one octave of home-scale degrees, velocity and CC 127,
    length 24 ticks (4 steps), drum 12 semitones.
  - Velocity ramps run between 40 % and 100 % of the step's velocity; "random" picks within
    that range. Ratchet hits share the step evenly; each hit is at most one spacing long.
    The pitch ramp does not move drum notes.
  - Swing counts steps from the pattern start, and moves everything on a loop's swung step
    (CC values too). Modulated CC lanes send at clock rate (24 per beat), only on change.
  - Random values restart from the seed at every loop start; a reseed event or a new seed
    (Return on F7, F7 on the Mod screen) takes effect from the next step.
  - Removing a modulator also removes its reseed events.
  - Notes and CCs now leave through a fixed-size timed queue (1024 entries, no allocation).
  - The deploy script installs a changed unit into the card's root (`/media/root-ro`,
    remounted writable for the copy) and into the running overlay.
  - Older state files load unchanged; only the saved octave selection resets to 0.
- Verified: 59 automated tests on Windows (ratchet timing and ramps, swing, sine and random
  modulators, reseed per pass, CC streaming, older state file, all new keys). The Pi's real
  state file loads. Timing on the Pi with the new engine, pattern playing, 6 windows of 10 s:
  normal priority worst lateness 5.5 to 13.2 ms, frames up to 11 ms; FIFO priority 40 worst
  lateness 0.42 to 0.52 ms, frames under 0.9 ms. The service now runs in that class.
- Reboot 2026-12-10: the engine came back in FIFO class priority 40, root on overlay with the
  card read-only, state loaded, Laptop port connected.
- Not verified: the new features by ear on the laptop; the deploy script's remount retry (the
  first remount failed as busy, a manual retry worked, the retry loop was added after).

## 6b. Milestone 4: routing and loop groups (build opened 2026-12-10)
Scope: per-project routing with a routing screen and library rigs, loop groups with choke,
the `^` / Esc / Tab rules (all from section 3).

**Status 2026-12-10: built and deployed; owner checks pending.**
- Key map changes. Managers: `^` edits (F8 Edit removed). Home: F4 routing screen. Routing:
  Up/Down select, F1 add, F2 or Del delete, F3 rename (loops follow), F4 port (cycles the
  ports that exist), F5 port typed, F6 channel, F7 store the rig in the library, F8 open a
  rig (Return opens). Loop list: F9 add a group, F1 on a group or voice row adds a voice, F10
  choke number of a voice (1..9, `-` none), Del or F2 on a group row removes the group with
  its voices, `^` on a group row opens its overview. Group overview: step mode keys on the
  selected voice, Up/Down and F9 (voice stack) select the voice, Tab switches to the voice's
  own editor and back. Step mode: `^` no longer leaves; Esc does.
- Choices made while building:
  - Loops per pattern raised from 16 to 32, so a kit fits beside other loops.
  - The loop list shows loops of their own first, then each group with its voices.
  - Overview: 2 characters per step in groups of four; on steps as one solid cell; values
    longer than 2 characters show as `**` (own value) or `..` (default).
  - A voice's Tab goes to its own 4 x 8 editor; a loop of its own still switches 4 x 8 /
    2 x 16 with Tab.
  - A port chosen with F4 is stored without ALSA's numbers ("rtpmidid:Laptop"), which can
    change between boots. Ports are matched by name part, as in the routing file.
  - A project without instruments (older files) gets the routing file's list at start; the
    routing file is now only that default rig.
  - While the rig changes, outputs are closed (notes released) until the port watcher has
    reopened them for the new list, so no note reaches a wrong channel.
  - Deleting an instrument is allowed; loops sending to it stay silent.
- Verified: 68 automated tests on Windows (choke timing, routing by name and rename, group
  rows and removal, rig store and open, overview drawing, all new keys). On the Pi: state
  loaded, instruments filled from the routing file, engine in FIFO class; the routing screen
  over the network shows the connected port; a channel change and its undo each reopened
  the outputs.
- Not verified: the channel change in the MIDI bytes; groups and choke by ear; the
  remount retry in the deploy script (no unit changed in this deploy).

### Screen emulator (built 2026-12-10)
- `seq-screen.exe [host[:port]] [--res 1024x768] [--diag 9.7] [--pc-diag 14] [--real]`.
  Defaults: the Pi at 192.168.0.147:7700, 1024 x 768 at 9.7", PC screen 14". Ctrl+R
  toggles true pixels and real size; Ctrl+Q quits. The title shows cells, millimetres and
  a warning if the real size does not fit. Like `seq-remote`, it replaces any viewer.
- Verified: 70 automated tests (ANSI parsing against the engine output split at many
  points; real size on a 14" 1920 x 1080 screen = 1221 x 916 px). On the workstation
  against the Pi: connects, draws the routing and home screens 1:1 in a 1024 x 768 client
  area with the console colours; Esc reached the engine and the screen redrew. `--real`
  sized the window to the formula (height 1032 px on the portrait 1080 x 2236 screen;
  Windows capped the width).
- Not verified: Ctrl+R toggling at runtime (Windows blocked synthetic input); the T480s
  itself; F-keys and arrows from a real keyboard.
- Screen size (decided 2026-12-10): one fixed grid, 85 x 32 cells (1024 x 768 in 12 x 24).
  Column 0 stays blank as a left margin; the UI draws on the 84 columns right of it. Rows
  from the bottom: F-keys (31), selection line (30), message or input (29). Lists, drawers
  and the song sequence use every row above. `seq-remote` sizes its console to 85 x 32
  (classic console only; Windows Terminal ignores it).
- Verified: 70 tests (the margin and the shifted columns on the wire; bottom rows). Deployed
  to the Pi; the emulator showed the home screen with margin and F-keys on the last row.
- Not verified: `seq-remote` console sizing on the laptop; every view on the real panel.
- Group membership key (decided 2026-12-10): F11 "Grp" on the loop list cycles the selected
  loop through no group, each group in order, and back to no group. A move clears its choke
  number (choke numbers belong to a group). F1 is unchanged. Verified by a test; deployed.
- Drum maps (decided 2026-12-10): an instrument may carry a drum map, a list of named sounds
  and their notes, stored with the project and in rigs. For loops sending to it, F5 Drum
  cycles the map's sounds and steps show their names; Return and Backspace do not edit
  note presets there. The routing screen shows the map size. No editor on the device yet:
  maps come from files.
- Example project (2026-12-10, `examples/demo_project.rs`): A minor, 122 BPM; drums
  (Laptop ch 10, Sub Analog Drums map of 17 sounds), bass (ch 2), lead (ch 3). Patterns
  a1 intro, a2 groove, a3 lead (two lead loops in thirds for the poly synth), a4 break;
  chain a1 "demo" plays intro, groove x2, lead x2, break, lead x2. Installed on the Pi; the
  previous project is kept as /data/seq/state.before-demo.json.
- Verified: 72 tests (drum map choices, names, fallback to note presets). On the Pi: the
  project loaded and all three instruments opened the Laptop port. Not verified: the sound.

## 7. Device mapping layer (agreed 2026-11-18)
Hardware details (BCR32 included) are unknown, so the engine never sees raw device MIDI.
- **Input:** a per-device profile file translates raw MIDI into engine actions, e.g.
  "encoder 5 turned +2", "track button 3 pressed". It covers absolute vs relative encoder modes.
- **Feedback:** the same profile maps engine values back to the device (rings, display).
- **Output:** the engine plays to named instruments; a routing file maps each to a port and channel.
- Profiles are data files, not code. PCR32's profile is written now; the BCR32's when it arrives.
- **PCR32 MIDI map** (`profiles/pcr32.json`; a BCR32 CTRL preset will be programmed to match):
  all CC on channel 16. Encoder turn CC 1–32 (relative, two's complement), encoder push CC 33–64,
  parameter buttons B5–B20 CC 65–80, track buttons CC 81–84, rec/mixer/reset/start-stop CC 85–88,
  footswitches CC 89–90. Press = 127, release = 0. Feedback returns on the same CC:
  ring = absolute value, lights = 127/0.
  App only: tempo CC 91 (relative, whole BPM); the engine reports tempo as one pitch-bend message
  on channel 16 (14-bit whole BPM). In the app, drag on the display = tempo, long press = host.
- **Milestone 1 surface behaviour:** track buttons select the track; PITCH (B5) is the only active
  parameter; encoder turn sets step note; encoder push toggles step on/off; start/stop and
  footswitch 1 toggle transport. Other controls are shown but inactive.

## 8. Notes: small jobs for the next build
Small fixes the owner has approved. They are collected here and done together in the next build,
then removed from this list.
- Pi clock after boot: the Zero has no battery clock and the read-only root keeps the saved time
  from advancing, so the clock starts at the last writable boot until network time corrects it.
  Log timestamps from the first seconds after boot are wrong. Harmless for the music.
- Pi console on a 1024 x 768 monitor (owner approved 2026-12-10): console font 12 x 24
  (e.g. Terminus) in `/etc/default/console-setup`, giving the 85 x 32 characters the engine
  draws. Engine unit gets `--tty /dev/tty1 --keyboard auto`; the login prompt on tty1 is
  turned off. Root changes go through the deploy script's remount. Verify with the monitor
  and keyboard plugged in.
- Chain pattern list editing (owner 2026-12-10): on the chain screen, at the cursor: add a
  pattern after the cursor, move the entry up or down, repeat it. Markers inserted between
  patterns: cue, loop in, loop out. A new chain has a loop in before the first pattern and a
  loop out after the last. What cue and the loop markers do during playback is to be settled
  before building.
- Findability (owner 2026-12-10): pattern swing (loop list F8) and song root and scale (song
  screen F1, F2) exist but the owner could not find them. Revisit in the key map cleanup.

## Changelog
- 1.13 (2026-12-10): Notes: chain list editing and markers; findability of swing and scale.
- 1.12 (2026-12-10): Drum maps on instruments; example project.
- 1.11 (2026-12-10): F11 moves a loop between groups.
- 1.10 (2026-12-10): Fixed 85 x 32 screen with left margin; built and deployed.
- 1.09 (2026-12-10): Screen emulator built; status in 6b.
- 1.08 (2026-12-10): Screen emulator for Windows specified.
- 1.07 (2026-12-10): Note: Pi console on 1024 x 768 with a 12 x 24 font.
- 1.06 (2026-12-10): Milestone 4 built and deployed.
- 1.05 (2026-12-10): Build stage opened for Milestone 4.
- 1.04 (2026-12-10): Choke by group numbers.
- 1.03 (2026-12-10): Groups are added in the loop list, voices added inside.
- 1.02 (2026-12-10): Voice selection keys; key map cleanup planned.
- 1.01 (2026-12-10): ^ only enters; Esc alone leaves.
- 1.00 (2026-12-10): Group overview; Tab as detail switch; ^ as enter edit everywhere.
- 0.99 (2026-12-10): Loop groups for any loops, drums first.
- 0.98 (2026-12-10): Voices have own length; drum loop = loop group.
- 0.97 (2026-12-10): Drum voices: full step parameters, own routing.
- 0.96 (2026-12-10): Dedicated drum loops with voice rows.
- 0.95 (2026-12-10): Opening a rig replaces the list; unmatched loops stay silent.
- 0.94 (2026-12-10): Routing per project; rigs in the library.
- 0.93 (2026-12-10): Back to discussion; routing screen from the project screen.
- 0.92 (2026-12-10): Reboot with the real-time unit verified.
- 0.91 (2026-12-10): Milestone 3 built and deployed; Notes items done.
- 0.90 (2026-12-10): Build stage opened for Milestone 3.
- 0.89 (2026-12-10): Swing range, ratchet details and fixed ramps; real-time priority to Notes.
- 0.88 (2026-12-10): Note corrected: on steps drawn as a solid bar across the field, ASCII.
- 0.87 (2026-12-10): Note: solid block for steps that are on.
- 0.86 (2026-12-10): Home/End rule refined by number of dimensions; implementation note.
- 0.85 (2026-12-10): Ratchets; Home and End each cycle one parameter dimension.
- 0.84 (2026-12-10): Swing per pattern with per-loop override.
- 0.83 (2026-12-10): Return fires the selected event by hand.
- 0.82 (2026-12-10): Several events per step.
- 0.81 (2026-12-10): Events entered with F7 in step mode.
- 0.80 (2026-12-10): Reseed targets one named modulator.
- 0.79 (2026-12-10): Seeded sample & hold; system event lane with reseed.
- 0.78 (2026-12-10): Step retrigger only on steps that are on.
- 0.77 (2026-12-10): Modulation direction: Mod screen, LFO per lane, CC lanes stream.
- 0.76 (2026-12-10): Back to discussion stage (owner).
- 0.75 (2026-12-10): On/off is a toggle without presets.
- 0.74 (2026-12-10): Owner confirmed sound on the laptop.
- 0.73 (2026-12-10): Milestone 2 built and deployed; key map, choices and verification recorded.
- 0.72 (2026-12-10): Compose mode only; F8 loop list; live editing and playback assumptions.
- 0.71 (2026-12-10): Build stage opened; Milestone 2 plan and approved defaults.
- 0.70 (2026-12-10): Page delete refused while referenced; blockers listed.
- 0.69 (2026-12-10): Manager books of 8 x 8 pages; imported parents bring child pages;
  no slot reordering.
- 0.68 (2026-12-10): Grid managers for chains and songs; F4 append to focus, F5 focus,
  F6/F7 library store and open.
- 0.67 (2026-12-10): Transport keys Space, Ö, Ä, `-`, `.`, clear of the step-key block;
  song-start key dropped.
- 0.66 (2026-12-10): Transport moved to Space, N, M, C, V, B; arrows free for cursors.
- 0.65 (2026-12-10): Navigation (F-keys deeper, Esc higher), home screen keys, pattern
  manager with 8 x 8 slots.
- 0.64 (2026-12-10): Composing/performance mode switched on the home screen.
- 0.63 (2026-12-10): Jump timing depends on composing or performance mode.
- 0.62 (2026-12-10): Pattern length as a pattern parameter decides when the chain advances.
- 0.61 (2026-12-10): Position moves by pattern instead of bar.
- 0.60 (2026-12-10): Transport keys always on; bar moves with acceleration; cue cycling;
  stop as pause plus jump.
- 0.59 (2026-12-10): Basic transport controls and their keys.
- 0.58 (2026-12-10): Pattern is the last slotted level; loops stay inside.
- 0.57 (2026-12-10): Slot principle for songs, chains and patterns.
- 0.56 (2026-12-10): Chains get project slots; songs refer to them.
- 0.55 (2026-12-10): A song is a sequence of chains.
- 0.54 (2026-12-10): Screen hierarchy home → project → song → chain → pattern → loop;
  playing scale per song.
- 0.53 (2026-12-10): BCR32 encoders set step values in step mode.
- 0.52 (2026-12-10): Presets stored globally; Shift+Return reserved for local presets.
- 0.51 (2026-12-10): Selection line above F-key names; drawer closes by Esc or timeout.
- 0.50 (2026-12-10): Step mode screen: step grid on top, preset drawers from the F-key strip.
- 0.49 (2026-12-10): Loops limited to 32 steps for now; 64 parked for later.
- 0.48 (2026-12-10): Step mode edits the loop selected before entering.
- 0.47 (2026-12-10): Hold Del plus step keys clears the current parameter on those steps.
- 0.46 (2026-12-10): Latch at loop end parked for loop parameters.
- 0.45 (2026-12-10): CC latch mode added.
- 0.44 (2026-12-10): CC lock and constant modes defined.
- 0.43 (2026-12-10): One lane per CC; Home/End as second preset axis (pitch: octave,
  CC: mode); octave loses its own F-key.
- 0.42 (2026-12-10): Pitch entry limited to home-scale degrees; 9 and 0 stay digits; CC
  presets typed as "cc vvv".
- 0.41 (2026-12-10): Home scale with snap to nearest on scale switch; octave as its own lane.
- 0.40 (2026-12-10): Pitch parameter takes scale degrees; note names belong to drum.
- 0.39 (2026-12-10): Step parameters listed; Return for exact value entry and new presets,
  Backspace deletes a preset.
- 0.38 (2026-12-10): Step mode: F-keys pick parameter and cycle presets, step keys write
  values; long press dropped.
- 0.37 (2026-12-10): Step-mode key block, press/release input, remote client for development.
- 0.36 (2026-12-10): Main interface direction: Pi screen and keyboard, text console UI.
- 0.35 (2026-11-20): Patterns as basic element with any loops; project slots; library holds
  templates only, editor level picks template level; "track" dropped. Replaces 0.34 library.
- 0.34 (2026-11-19): System-wide library; projects, songs, chains, patterns refer to its elements.
- 0.33 (2026-11-19): Song and project added to the naming.
- 0.32 (2026-11-19): Naming agreed: loop, pattern, chain, repeat.
- 0.31 (2026-11-18): Back to discussion stage (owner); build paused after Milestone 1.
- 0.30 (2026-11-18): Milestone 1 verified end to end (power-cut test passed); notes item: Pi clock after boot.
- 0.29 (2026-11-18): Harmony direction recorded: degree entry, accidental lane, density control, keyboard transpose.
- 0.28 (2026-11-18): Direction recorded: step data as lanes with parameter locks and automation.
- 0.27 (2026-11-18): Card reflashed as seqpi with read-only root and `/data`; engine and configs
  moved to `/data/seq` (owner's choice); card layout and boot settings recorded.
- 0.26 (2026-11-18): Services, clean shutdown and deploy script recorded; notes item (rtpmidid
  silent-session timeout) done.
- 0.25 (2026-11-18): Notes list for small approved jobs; first entry: rtpmidid silent-session timeout.
- 0.24 (2026-11-18): Engine and rtpmidid running on the Zero W; cross-build recorded. PCR32 tempo
  control (app only) added to the MIDI map.
- 0.23 (2026-11-18): PCR32 MIDI map and Milestone 1 surface behaviour recorded.
- 0.22 (2026-11-18): BCR32 control set researched and recorded (corrects earlier "4 buttons").
- 0.21 (2026-11-18): Build stage opened by the owner.
- 0.20 (2026-11-18): Version control: single local repo, GitHub remote later.
- 0.19 (2026-11-18): Milestone 1 defined.
- 0.18 (2026-11-18): Engine also runs on Windows for development and tests.
- 0.17 (2026-11-18): Deploy and rollback over SSH; engine as systemd service.
- 0.16 (2026-11-18): Autosave and resume-after-power-cut decided.
- 0.15 (2026-11-18): Power-cut safety: read-only root, data partition, atomic saves.
- 0.14 (2026-11-18): Pi is clock master; clock source kept swappable for later external sync.
- 0.13 (2026-11-18): Device mapping layer agreed.
- 0.12 (2026-11-18): OSC deferred to a later second control channel; device mapping layer proposed.
- 0.11 (2026-11-18): PCR32 decided as native Android RTP-MIDI app; RTP-MIDI confirmed; laptop is any LAN laptop.
- 0.10 (2026-11-18): Network MIDI proposal (RTP-MIDI) and VST host (Cantabile Lite) recorded.
- 0.9 (2026-11-18): Rust confirmed.
- 0.8 (2026-11-18): Roles set; Rust proposed with dual-target build and thread layout.
- 0.7 (2026-11-18): Spare Zero W confirmed; upgrade deferred on cost.
- 0.6 (2026-11-17): Prototype on Pi Zero W, migrate later; portability constraints recorded.
- 0.5 (2026-11-17): Rig before workflow; workflow questions deferred.
- 0.4 (2026-11-17): Recorded open-ended intent and its directions; extensibility made a core requirement.
- 0.3 (2026-11-17): Role split decided: BCR32 is controller surface only; Pi does all sequencing.
- 0.2 (2026-11-17): Surface confirmed as BCR32; specs from the product page added.
- 0.1 (2026-11-17): Initial big picture: Pi host, USB-MIDI, network MIDI from day one, BCR surface, phone emulator.
