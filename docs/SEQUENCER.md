# MIDI Sequencer — Design Document

**Version:** 2.91
**Stage:** Build, opened 2026-12-25 (owner: "full build. discussion finished, start building"): Milestone 8, the big rewrite with the full architecture (section 6f); scope approved 2026-12-25, built and deployed 2026-12-25, owner checks pending. Earlier: discussion 2026-12-13 to 2026-12-25 (interface rework, coding rules). Earlier: build 2026-12-13 (Milestone 7: chain timelines, song grid, import folders; built and deployed 2026-12-13, owner checks pending). Earlier: build 2026-12-13 (Milestone 6: hidden IDs, Euclidean editing, adding by browsing; built and deployed 2026-12-13, owner checks pending). Earlier: discussion 2026-12-13, build 2026-12-11 (Milestone 5: inbox items of 2026-12-11 and chain swing, cue marker, key map cleanup, free grid cursor; built and deployed 2026-12-11, owner checks pending). Earlier: discussion 2026-12-11, build 2026-12-10 (Milestone 4: per-project routing with a routing screen and rigs, loop groups with choke, `^`/Esc/Tab rules, then Notes, loop markers, feedback fix), discussion 2026-12-10, build 2026-12-10 (Milestone 3), discussion 2026-12-10, build 2026-12-10 (Milestone 2), discussion 2026-11-18 to 2026-12-10.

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

## 2a. Inbox (owner, unsorted)
Ideas as the owner drops them, in arrival order, recorded as said. Each is discussed one at a
time and then moved into section 3 or the Notes.
- 2026-12-18: Loop editing modes as layers that are switched in and play together, each with
  its own length and restart on/off: step grid (the step editor), Euclid (length, pulses,
  rotation). Example: a 16-step bassline plus Euclid 7,4,0 ghost notes. Grown into: loops
  have drivers and generators assigned to lanes. A step clock driver per loop is mandatory
  and drives the steps; more drivers can be added (Euclids, half tempo, ...) and assigned to
  lanes. Generators are small scripts that produce a value per step when called, assigned to
  lanes. Reverses "Euclid written once" if adopted.
  - Agreed 2026-12-18: generator scripts are available everywhere (library). Drivers and
    generator instances are always children of the loop (owner, 2026-12-18; replaces
    "instances in the pattern"). A pattern still sounds the same wherever it is placed.
    Sharing one generator between loops goes through the song's modulation matrix: one lane
    sends into an input, others take the output.
  - Confirmed 2026-12-18: both drivers and generators in the loop. Each pattern gets an
    internal 4 x 4 matrix for sharing between its own loops, so the pattern stays
    self-contained. Same rules as the song matrix (gain on send and take, one source lane
    per input, loops refused on edit and on write, crossings settable from system lanes).
    Buses named pin1..pin4 and pout1..pout4 (agreed 2026-12-18).
  - A loop can have more than one lane for the same parameter, e.g. two note-pitch lanes:
    the step grid's bassline and Euclid ghost notes (owner, 2026-12-18). Lanes are ordered
    (move up/down). In mono situations the lowest lane takes precedence. Instrument
    definitions get a mono/poly setting.
  - A generator advances only when its lane's driver fires (agreed 2026-12-18). On a step
    clock lane once per step; on a Euclid-driven lane only on the pulses.
  - Refined (owner, 2026-12-18): each generator has a setting "advance on step or on pulse":
    on step it moves with the loop's step clock, on pulse only when its lane's driver fires.
  - Modulators become generators (agreed 2026-12-18): today's modulators (sine, triangle,
    saw up/down, square, random sample & hold; rate, depth, offset, retrigger, seed) become
    the LFO generator; existing ones carry over. Randomizer and Turing Machine join it.
  - Randomizer generator: a new seeded value in a set range each time it advances.
    Generators keep
    state between calls; random ones use the lanes' seeded source (Reseed), so a song
    replays the same from the same seed.
  - Example, Turing Machine generator: a loop of bits (length setting) that moves one place
    per call; a change probability flips the bit coming round (0 locked, middle mutates,
    full locks at double length). The bits read as a number 0..1, range-converted to the
    lane (e.g. degrees of the song's scale). On a Euclid-driven degree lane this gives
    rhythm from the Euclid and an evolving melody from the register: the postponed
    "rhythm and pitch decoupled" idea, with no new concept.
- 2026-12-18: Note effects after the step's output, e.g. an echo (MIDI delay): time,
  repeats, velocity drop per repeat, optional pitch step. Ratchets are its in-step relative.
  Owner agrees in principle. Echo times are free: added notes use the timed queue, not
  the 6 ticks.
  - Concept (agreed 2026-12-18): a note effect is a small script that takes the notes a
    loop sends on a step and returns notes (changed, added, also later, or dropped).
    Scripts in the library, instances children of the loop. A loop has an ordered chain of
    them, processed top to bottom as signal flow (like inserts; the one place where order
    is not "lowest wins", since nothing collides). Each has an on/off switch, so it can be
    punched in. Runs as stage 6, after the step's output, within the queue budget.
  - Candidates: echo, chance (drop with a probability), chord (add scale degrees above),
    transpose, arpeggiator (spreads the notes of a step over time, holding them until the
    next notes arrive).
- 2026-12-18: Loop-breaker: glitches and reshuffles a loop, punch-in effect (owner). Fits as
  a driver: it changes which step plays (repeat, reverse, jump), not the values, and takes
  over from the step clock while punched in.
  - It can play any step at any moment, in any order, and in bursts inside a step (e.g. 1/64)
    through the same timed queue as ratchets (up to 8 hits per step). On release the step
    clock takes over at the position it would have reached anyway.
  - Drivers are a list too (owner, 2026-12-18): a loop has an ordered list of drivers, the
    step clock at the top. Example: a normal loop on the step clock, a remix driver below it;
    punched in it takes over, on release the step clock is back. Lowest row takes
    precedence, as everywhere.
  - Every lane's default driver is the loop's; other drivers can be assigned to a lane, and
    each lane's assignments are ordered the same way.
  - Clarified (owner, 2026-12-18): every driver has an active switch (on/off, e.g. toggled
    by a punch-in), independent of pulses. The lowest driver whose switch is on drives, with
    its own rhythm (a Euclid that is on drives, resting between its pulses). A loop or lane
    with no active driver does not move. There is no premade list: the default is one step
    driver, which can be replaced; others can be added and ordered.
  - Loop groups (agreed 2026-12-18): a group (e.g. a drum kit) has its own driver list, and
    its voices follow it by default, as lanes follow their loop. A voice can have its own
    driver list instead. Example: a remix driver on the group breaks the whole kit; a voice
    with its own list keeps playing straight.
  - Song drivers (agreed 2026-12-18): the song holds eight named drivers, sd1..sd8. Any loop
    or lane can add one to its driver list; same on/off switch and "lowest wins" rules.
    Punching in a song driver steers every loop that lists it together, e.g. one remix
    punch-in for drums and bass. Not a matrix: drivers carry steps, not values.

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
  Interface (owner, 2026-12-25): a rig is the library template of a routing and keeps the
  name "rig". Rigs are listed in the library with the other templates, no screen of their
  own; the routing screen stores and opens them.
  Naming (owner, 2026-12-25): the project's instrument list is its rig, and the routing
  screen is the rig screen. "Routing" is no longer a term in the interface.
  A new project starts with a copy of the default rig from the library (owner, 2026-12-25),
  so the first note plays at once. It replaces the separate routing file. The default rig is
  the library rig named "default"; no extra mark (owner, 2026-12-25).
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
  - Interface (owner, 2026-12-25): the library is system-wide and sits beside all projects,
    a universal store for every type of element. It is not part of any project screen; it is
    reachable from wherever elements are handled. A project owns its element tree; an
    imported element is added to that tree.
  - Scripts and tunings follow the same rule (owner, 2026-12-25): a project copies every
    generator script, note-effect script and Scala file it uses into its own tree. Editing
    the library's copy never changes a project. This replaces "scripts live in the library"
    for playback; the library only offers them.
  - Presets belong to the project (owner, 2026-12-25), replacing global presets. The open
    point on Shift+Return "store locally" falls away. A new project starts with the default preset set built
    into the code; preset sets can also be stored in and opened from the library (agreed
    2026-12-25).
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
  - Books by level (owner, 2026-12-25): the project keeps all three books in its data, so an
    element can be used by any parent. Each book is shown where its elements are added: the
    project screen shows the song book, the song screen the chain book, the chain screen the
    pattern book. Loops have no book; they live in their pattern.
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
- Modulation matrix (direction 2026-12-13, not scheduled; owner: "maybe at some point"):
  - Lives in the song, for cross-modulation between what plays (owner, 2026-12-18).
    Generators inside patterns are a separate thing (see Inbox, 2026-12-18).
  - Shape (owner, 2026-12-18; replaces "every lane to every lane" below): a fixed 8 x 8
    matrix with named inputs in1..in8 and outputs out1..out8. Crossings -1 .. 1; values are
    range-converted automatically.
    - Any lane can send into one input, with a gain (default 1). Each input takes one source
      lane only.
    - Any lane can take any output, with a gain as modifier. An output can feed any number of
      lanes.
    - Loops and patterns refer to inputs and outputs by name, like buses, so any pattern can
      use them.
    - Feedback (agreed 2026-12-18): an edit that closes a loop (a lane's send coming back to
      it through the matrix) is refused, with the path shown. Same rule as below.
    - The matrix is a child of the song (owner, 2026-12-18). System lanes can set crossings
      per step, e.g. the event (1, 5, 0.75): in1 to out5 at 0.75.
    - Such events are checked for loops when written into the lane (agreed 2026-12-18), with
      the same refusal and path message. Playback never needs the check.
  - A creative tool. Pretty much every value in lanes (MIDI and system) can modulate any other.
  - A real matrix: sources x destinations, an amount of -1 .. 1 per crossing.
  - Automatic range adaptation: the amount scales to each destination's own range.
  - Instant modulation: a value takes effect on the same step.
  - Feedback protection: setting a crossing away from zero follows the cables from its
    destination. If that reaches its source, the crossing would close a loop and is refused,
    with the loop shown (e.g. "loop: B -> C -> A"). The diagonal is always blocked. The check
    runs only on edits and visits each value at most once.
  - Without loops the values form a fixed order (each after all its sources), rebuilt only when
    the matrix changes. Playback walks that list.
  - A feedback mode (one-step delay, tape-echo style loops) may come later.
- Euclidean editing in the step editor (agreed 2026-12-13, not scheduled):
  - F8 opens Euclid mode. The settings area shows three fields: Steps,
    Pulses, Rotation. Tab moves between them.
  - The step keys work as a number pad: key n sets the current field to n. Rotation: key 1 is
    no shift, key n shifts by n - 1.
  - Each press redraws the grid at once; lit keys show where the pulses land.
  - Return writes the result into the On lane (pulse steps On, all other steps Off). Esc
    discards it. Other lanes are untouched.
  - Steps is the length of the Euclid figure only. The figure is written repeated across the
    loop; the loop length stays a separate loop setting. If the loop length is not a multiple
    of Steps, the last figure is cut at the loop end (e.g. 5 + 5 + 5 + 1 in 16 steps).
- Euclid for melody (intent agreed 2026-12-16, details open, not scheduled). To be revisited:
  the owner found the 2026-12-16 talk too hectic and overcomplicated (2026-12-18). Everything
  below is provisional until then. All three:
  - Euclid on any lane: the pulses get a value (e.g. octave +1 on E(3,8)), not only On.
    Overlay: the pulses write their value, every other step keeps what it had (agreed
    2026-12-16). To start clean, clear the lane first.
  - The On lane overlays too (agreed 2026-12-16): pulses turn steps On, steps already On stay
    On, so figures stack (E(3,8) over E(4,16)). This changes Milestone 6, where Return
    turned every other step Off.
  - Lane and value (agreed 2026-12-16): F8 writes to the parameter shown in the step editor,
    with its selected preset, as if the step keys were pressed at the pulses. One value per
    figure; alternating values take two runs with different rotations.
  - Written once (agreed 2026-12-16): Return writes the steps; the figure is not kept. Live
    movement (e.g. a sweeping rotation) comes later through the modulation matrix.
  - Figures layered: several lanes each with their own figure and rotation; the melody comes
    from where they overlap.
  - Rhythm and pitch decoupled: each pulse takes the next note from a short note list, like a
    gate pattern clocking a separate step sequencer. 5 pulses over 3 notes repeat every 15.
    This is a new engine concept: the note no longer belongs to a step. Discussion postponed
    by the owner (2026-12-16).
- Scala tunings and pitch bend output (intent agreed 2026-12-18, not scheduled):
  - A song's scale can be a loaded Scala file (.scl), next to the built-in scales. Degrees
    pick its steps; the octave lane moves by its repeat interval.
  - Degrees are unrestricted: they reach every step of the file, so a full 128-tone list
    without octave repeat (Colundi) plays complete. For such a list the octave lane has no
    use.
  - Instrument setting "tune by pitch bend" with a bend range: the engine sends the nearest
    MIDI note plus the bend to the exact frequency. Mono per channel; works on any synth with
    pitch bend. Off: plain notes, for synths that load the Scala file themselves, and drums.
  - Mono only for now (owner, 2026-12-18). Polyphonic tuning through MPE output (one channel
    per note, e.g. Shrub on the M-VAVE FM-1) was looked at and set aside.
  - Background: Colundi (Grant Wilson-Claridge, used by Aleksi Perälä) is 128 absolute
    frequencies; Tubbutec publishes it as a Scala file. A handful of its tones plus their
    octaves makes an ordinary octave-repeating scale.
  - Idea (owner, 2026-12-18): Scala files measured from a real instrument, e.g. one gamelan
    ensemble's slendro or pelog. Ear-tuned traditions differ per instrument, so a file
    captures one instrument's tuning. Paired detuned voices (Balinese ombak, the beating
    shimmer) could come from two instruments with slightly different files.
- Element references and names (agreed 2026-12-13, not scheduled):
  - All elements are named, so grid names (e.g. a2, b4) are not needed. Pages need not be
    grids; technically lists would do. The owner likes the grid view, so it may stay as a view.
  - References use hidden IDs: each element gets an internal number the user never sees.
    Chains, songs and other parents point to children by ID, not by grid position.
  - Names are labels only. Renaming touches no reference; an import brings new IDs and never
    clashes.
  - Duplicate names are allowed. Entering a name that already exists in the project flashes a
    warning on the message line.
- Chains as song parts (agreed 2026-12-13): chains are the element that mainly serves to
  build the musical parts of a song (intro, verse, chorus, phrase 1, breakdown, outro). Intent
  only: no part type and no new level; the name says what the part is. Parallel patterns in
  chains (Inbox) are what make chains work as parts.

- Parallel patterns in chains (agreed 2026-12-13, not scheduled; owner's words first):
  patterns can be placed in chains in parallel, e.g. a pattern that holds only bass
  and a pattern that holds drums. By default patterns sit on a regular grid, but they can be
  placed off grid too. Both workflows stay: all loops in one pattern (likely used most often)
  and the more advanced parallel patterns. If two instruments collide in parallel patterns, the
  last added has precedence, per instrument: the earlier pattern's loops for that instrument
  go silent while the later one plays.
  Discussion 2026-12-13 (in progress): the chain becomes a timeline. Page categories lead to
  tracks on it (rows). A song attribute "pattern grid", default 16 steps; it is also the
  default in pattern and loop editing and can be changed per element. Appending a pattern to
  a chain: the user picks the pattern and an append mode: snap to last, snap to grid, pause n
  steps, snap to grid plus offset, snap end to grid.
  Agreed: the append mode is applied once, when appending, with the grid of the song in focus.
  The chain stores each placed pattern's absolute start step, so a chain plays the same in
  every song.
  Agreed: a placed pattern lands on the row of the page it comes from; the chain shows one row
  per page in use. On one row one block plays at a time: a block starting cuts the one before.
  Agreed: collisions across rows go by time. When patterns on different rows send to the same
  instrument at the same moment, the one that started most recently plays; the others' loops
  for that instrument are silent until it ends. This replaces "last added".
  Agreed: markers (loop in, loop out, cue) become step positions on the timeline. Several loop
  pairs per chain still work. A block that spans a loop in plays from its middle after the
  jump.
  Workflow principle (owner): the flow leads to grid and pattern work, to keep the sequencer
  feel. Flexible placement and transport stay possible, but detailed adjustments sit one level
  deeper in the workflow.
  Agreed chain screen: the top level is the grid (rows = pages, one column = one grid unit,
  cursor by cell, blocks named across their cells, append/delete/move in whole cells, markers
  on cell lines). Append modes there: snap to last, snap to grid. One level deeper, in a
  selected block's settings (F12): exact start step, offset from the grid line, snap end to
  grid, pause n steps, markers off the grid lines. A block off the grid shows marked (e.g. ~).
  Agreed: a new pattern and a new loop get the length of the song grid in focus (default 16);
  both can be changed per element. Changing the song grid later leaves existing patterns and
  loops as they are.
- (empty)
  Agreed: the pause is counted in steps.
- Named pages as categories (agreed 2026-12-13, not scheduled): a page does not only organize
  elements, it links them logically, e.g. the entries of the drum patterns page are all
  "drum patterns". Covered by page names and rows from pages on the chain timeline; a
  category carries nothing more (no default instrument).
- Library with children (agreed 2026-12-13, not scheduled; owner's words first): a project
  holds the full tree of elements. An element saved to the library is saved with all its
  children; an element loaded brings in all its children. Its pages are added to the
  project's pages, marked imported. Saving and loading with children already works (Milestone
  2 library, new IDs since Milestone 6).
  Agreed: each import gets a folder named after what was opened, with its pages inside
  (e.g. "demo / drums", "demo / bass"). A second import of the same name gets its own folder
  ("demo 2"), so imports never mix with the project's own pages or with each other. The
  project's own pages stay at the top level. Timeline rows of imported pages read
  "demo/drums". The manager's page line and the add browser gain the folder level.
- General direction (owner, 2026-12-13): the sequencer may become powerful and feature-heavy,
  but the main workflow stays lean, creative and simple. Detail goes one level deeper. The
  balance between the two is decided carefully, case by case.
- Precedence, universal architecture decision (owner, 2026-12-18): where values collide in a
  mono situation, order decides and the lowest entry wins. This holds at every level: lanes
  for the same parameter inside a loop, and loops sending to the same mono instrument
  inside a pattern. Lanes and loops can be moved up and down to set the order.
  - Why: top entries hold the longer, standard idea; entries below add the variations, so
    the variation is heard where they collide.
  - The chain follows it too: on equal start steps the rightmost track wins (2026-12-25).
- Every setting is reachable from system lanes (owner, 2026-12-18): practically every setting
  in the system (drivers, generators, note effects, matrices, instruments, ...) can be set
  from a system lane at any step, with ramping like a CC. Since lanes can take matrix
  outputs, this is also how modulation reaches settings (e.g. an LFO turning a Euclid's
  rotation). No separate mechanism.
  - System lanes can be added to any loop. Each holds any number of system controllers
    (SC, the system's counterpart of a MIDI CC). SCs of the same type from all system lanes
    are merged. SCs can drive MIDI CCs and CCs can drive SCs, with automatic range
    conversion (owner, 2026-12-18).
  - Merge rule (agreed 2026-12-18): when same-type SCs set different values on the same
    step, the lowest entry wins; values are not mixed. Between collisions the last value
    holds.
  - The tempo SC is owned by the song (owner, 2026-12-18): tempo is a song setting, and like
    every setting it is also an SC, so system lanes can write it (collisions: lowest wins).
  - Locks (agreed 2026-12-18): any SC write can be a lock, a temporary change. While the lock
    holds, the setting follows the lane; the lock ends when the block that wrote it stops
    playing, and the setting returns to its own value. Example: a breakdown pattern ramps
    the tempo down, the next pattern starts at the song tempo.
  - Value forms (owner, 2026-12-18): where it makes sense, an SC value is absolute, a
    difference (+0.3, -21) or a multiplier (*1.05, *0.75).
  - Differences and multipliers apply to the setting's own value, never to the current
    value, so a loop sounds the same on every pass (agreed 2026-12-18).
  - MIDI CC lanes get the same three forms (owner, 2026-12-18); their reference is the
    lane's default value.
- Step evaluation order (agreed 2026-12-18): every step is computed completely before anything
  goes out.
  1. Drivers decide which lanes fire on this step.
  2. Generators compute their values.
  3. Matrices: the pattern's 4 x 4, then the song's 8 x 8, in the fixed order worked out on
     each edit (loops are refused, so it always exists).
  4. Lanes combine: gains, "lowest wins" for collisions, clamp to each parameter's range.
  5. Output in one burst at the same timestamp: CCs and pitch bend (including Scala tuning
     bend) first, then note on.
  A time offset for CCs, for synths that lag, only if a real synth shows the problem.
- Focus is dropped (owner, 2026-12-25): no element is "in focus" any more.
- Step programming F-keys (agreed 2026-12-25): F1 On (no presets, step keys toggle), F2 Note
  (degree or drum sound; `-`/`+` octave), F3 Vel, F4 Len, F5 Rtch (hits; `-` velocity
  ramp, `+` pitch ramp), F6 CC (`-`/`+` mode: lock, constant, latch), F7 Sys (value and
  trigger SCs; mode for value SCs), F8–F11 free, F12 properties.
  Built-in presets: Note degrees 1–5, octave −2..+2 (default 0); drum map sounds; Vel 40,
  64, 90, 110, 127; Len ½, 1, 2, 4 steps; CC 0, 32, 64, 96, 127; Rtch 2, 3, 4, 6, 8 hits;
  value SCs min, ¼, ½, ¾, max of their range; trigger SCs the triggers available.
  Never silent (owner, 2026-12-25): On writes nothing; empty cells play the lane default.
  New loops default to velocity 100, length 1 step, note degree 1 octave 0. The velocity
  default is at least 1.
- Events merge into system lanes (owner, 2026-12-25): an event is a trigger SC, an SC with no
  value that fires once on its step (e.g. "reseed vel"). The event lane type is gone; value
  SCs and trigger SCs share system lanes.
- Gaps closed (agreed 2026-12-25):
  - Context: a pattern played alone takes tempo, swing and grid from the song and chain
    navigated through to reach it.
  - Copy: in a book overlay, `^` on an element makes an auto-renamed copy in the next free
    slot.
  - Book pages: the cursor moves up onto the page line; `^` adds a page, Return renames,
    Backspace deletes (refused while in use, blockers listed).
  - Backspace on an element in a book deletes it (refused while in use, blockers listed).
  - Compose/perform mode is dropped until it has a job (its only effect was jump timing).
  - Project name: `^` on the home screen asks for it; project properties have a name row.
  - Preset sets: project properties have "store presets in library" and "open presets from
    library", next to the rig rows.
  - Mute and solo in editors: M/S cells at the start of each voice row in the group view and
    on the loop's title line in the loop editor; Return toggles.
  - Firing an event by hand is dropped: reseeding by hand is the generator overlay's Reseed.
  - Library browser: Backspace deletes an item; renaming is storing again under the new name.
  - Files into the library stay outside the interface: an import folder on the Pi, filled
    from the laptop, listed by the browser. Scripts and drum maps are edited as files on the
    laptop for now.
- Base interface first (owner, 2026-12-25): the goal is a coherent, working, smooth interface
  built on scrolling through lists; shortcuts come later as an optimisation. ö/ä position
  jumps are dropped for now.
- Universal navigation (owner, 2026-12-25, for the workflow and UI milestone): all F-key
  shortcuts are cleared for now, on every screen, the step editor included. Navigation is
  built from the cursor (arrow keys), Return, Esc, `^` and Del alone. The separate manager
  entries go. Tab stays: more or less detail. The F-key row stays on screen; the F-keys get
  shortcuts assigned at the end of development (owner, 2026-12-25).
- Ordered lists (owner, 2026-12-25): in every list of elements in order, `^` adds a new
  element below the highlighted one. Each such list starts with a `°` row, so a new element
  can go before the first real one.
- Assembly screens (owner, 2026-12-25): the main screen of every level is its assembly
  screen, where its children are put in order (project: songs; song: chains; chain: pattern
  blocks; pattern: loops). `^` opens the child book as an overlay to pick from; the pick goes
  in below the highlight. The book also offers "new", which creates a child and goes straight
  to its assembler or editor.
- Opening from the library (agreed 2026-12-25): the book overlay offers "library" next to
  "new". It browses library templates of the book's type; a pick is copied into the project
  and placed like any book pick.
- Storing to the library (agreed 2026-12-25): every element's properties have a row "store in
  library", which saves the element with all its children. Loops and groups have it in their
  own properties overlay.
- F12 properties (owner, 2026-12-25): everything that is not assembling or editing sits in
  the level's properties overlay, opened with F12 on every level. F12 is the one F-key left.
  Inside it the standard navigation applies (arrows, Return deeper or edit, Esc back); F12
  closes it again. The project's properties hold its rig; Return there opens the rig screen.
  The project screen itself is only the song sequence, starting with its `°` row.
  Not nested (owner, 2026-12-25): every level has exactly one assembly screen and one
  properties overlay. Anything inside them (e.g. the rig screen inside the project's
  properties) is reached with Return and left with Esc, never with another F12. F12 separates
  composing (assembly and editing) from setup jobs (properties).
- Screen layout, universal (owner, 2026-12-25): in assemblers and editors the larger left
  part of the screen is the assembly area; a narrower slice on the right holds additional
  commands and menus. Every container is separated by frame characters.
- Sub-screens, universal (owner, 2026-12-25): every sub-screen is an overlay with a frame and
  a margin to the screen border. Whatever stays visible outside it is dimmed. Nested overlays
  all have the same size and margin; each covers the one beneath (agreed 2026-12-25).
- Song properties (agreed 2026-12-25): name, tempo, root, scale (or .scl file), grid.
- Moving elements (agreed 2026-12-25): Shift + Up/Down moves the highlighted element one place
  in any ordered list. On the chain, Shift + Up/Down moves a block in time (one line) and
  Shift + Left/Right moves it between tracks.
- Two cursors (owner, 2026-12-25): a playhead cursor shows the play position, next to the
  operation cursor, which stays as it is. The view follows the operation cursor only; a
  playhead off screen is shown by an arrow at the top or bottom edge (agreed 2026-12-25).
- Free cursor (owner, 2026-12-25): the cursor owns the whole screen with no restrictions. The
  arrow keys cross frame borders, e.g. from the assembly area into the right slice and back.
- Song drivers and the song matrix are composing, not setup, and not assembly (owner,
  2026-12-25): they are entries in the song screen's right-slice list; Return opens each on
  a screen of its own, Esc returns.
- Chain assembly (owner, 2026-12-25): on the timeline `^` opens the pattern book; the picked
  pattern lands at the cursor cell, on its page's row. "After the last block" (snap to last)
  is dropped.
- Chain assembler (owner, 2026-12-25; replaces the grid of Milestone 7 and the line above):
  assembly happens in the assembler, never by opening the child.
  - Time runs down the screen. The first column is the step number.
  - A new chain's first pattern goes in at step 1. The next line's number is simply the next
    block's start step (condensed view).
  - Tab expands the list to one line per step.
  - The step numbers (block lines or single steps) scroll on far past the end, so the cursor
    can be placed after a pause: the cursor simply moves down past the end through empty
    lines (owner, 2026-12-25). In the condensed view the empty lines past the end count in
    song-grid units (49, 65, 81 at grid 16); in the expanded view single steps (agreed
    2026-12-25).
  - Expanded view: a step already covered by a block in that track shows `!`. A pattern can
    still be inserted there (owner, 2026-12-25); as before, a block starting cuts the one
    before it in its track.
  - Precedence (owner, 2026-12-25): per instrument, the block that started most recently
    plays; on equal start steps the rightmost track wins (track 1 holds the standard idea,
    tracks to its right the variations). Replaces "the bottom row wins".
  - The chain's properties have a "tracks" setting: the number of columns for parallel
    patterns (replaces rows from pages).
- Transport by level (owner, 2026-12-25): Space plays the level you are on. Project screen:
  the song sequence; song: the song; chain: the chain; pattern screen and editors: the
  pattern on repeat.
- Markers by level (agreed 2026-12-25): loop in, loop out and cue work on every level that
  orders time (project, song, chain). Only the level being played obeys its markers; the
  markers of the levels below are ignored. Example: loop two chains of a song by placing
  loop in and loop out around them in the song's list and playing from the song screen.
- Transport and marker keys (owner, 2026-12-25), on the navigation block above the arrows:
  PgUp sets the cue, PgDn jumps to the cue, Home sets loop in, End sets loop out, Del toggles
  the loop. Ins is free. Backspace takes over Del's old role (delete, clear) everywhere.
  PgUp, Home and End set their marker on the cursor's line (agreed 2026-12-25); `-` and `.`
  lose their transport roles.
  Display (agreed 2026-12-25): a narrow marker column next to the step number or list
  position shows `[` loop in, `]` loop out, `>` cue. With the loop toggled off the brackets
  are dimmed.
  New chains, songs and projects start without markers (owner, 2026-12-25); the automatic
  loop around a new chain and the loop out that follows its end are dropped.
  Open, parked for the editor discussion: Home/End no longer cycle a parameter's second
  axis (octave, CC mode, ratchet ramps); that axis needs another key. Resolved below.
- Step programming keys (owner, 2026-12-25): F-key shortcuts return, reserved for step
  programming only. An F-key selects a function (parameter) and cycles its main preset
  axis. `-` and `+` take over Home/End for the further axes, following the parameter
  dimensions rule: one extra axis, `-`/`+` step it down/up; two extra axes, `-` cycles the
  first and `+` the second. F12 stays properties.
- Loop editor layout (owner, 2026-12-25): by default all lanes show as rows, steps as
  columns. Tab collapses to one row per voice that shows each step's velocity.
  Velocity signs (agreed 2026-12-25): four levels `░ ▒ ▓ █` (code page 437 shade blocks,
  to confirm in the Pi's Terminus font); ASCII fallback `. o O @`. `-` marks no value, step
  off or zero.
  Width (agreed 2026-12-25): 3 characters per step (lane label about 8, 16 steps, right
  slice about 24 of the 84 columns). Longer values are cut to 3; the cell under the cursor
  shows in full on the info line.
  Step keys (agreed 2026-12-25): `1–8` for steps 1–8, `Q–I` for steps 9–16. With 32 steps
  later, the same 16 keys act on the visible 16-step window.
  Lane choice (agreed 2026-12-25): step keys write into the lane on the operation cursor's
  row. An F-key moves the cursor to its function's lane; pressing it again cycles the
  presets. With several lanes of one function the F-key goes to the nearest; arrows reach
  the others.
  Adding lanes (agreed 2026-12-25): `^` opens a small choice overlay of lane types (note,
  velocity, length, CC, ratchet, system); the lane goes in below the highlight. A CC
  lane asks for its controller number.
  Right slice (agreed 2026-12-25): drivers, generators, note effects, matrix connections
  (sends and takes); Return opens each as an overlay. Euclid is a driver in the driver list,
  not an editor mode of its own. Properties: name, destination, length, swing, choke, group,
  loop-wide note.
  Actors (owner, 2026-12-25; replaces the parts in the right slice): drivers, generators,
  note effects and matrix links are called actors. The editor's left pane splits: lanes in
  the top two thirds, the actors panel in the lower third. It lists everything acting on
  the loop, wherever it lives, tagged with its level (loop, group, song): one line per actor
  with its target and its current value, updating while it plays. `^` in the panel adds a
  new actor; Return opens one. The right slice keeps only the preset drawer.
  `^` adds at the editor's level (owner, 2026-12-25): the loop editor adds to the loop, the
  group editor to the group. Song actors (sd1-sd8, the song matrix) are added on the song
  screen; in a loop's panel they show tagged "song" and Return opens them there too.
  Played values (owner, 2026-12-25): while the pattern plays, each step cell shows the value
  its step played the last time through (after drivers, generators, matrices and locks),
  updated as the playhead passes. A value an actor moved away from the programmed one shows
  in its own colour. Stopped, cells show the programmed values. The engine computes a step
  only when it plays, so values ahead of the playhead cannot be shown.
  Lane settings (agreed 2026-12-25): Return on a lane's label opens its settings as an
  overlay: its own driver list and default value. The value form (absolute `64`, difference `+10`,
  multiplier `*0.75`) is part of each value, for CC and SC alike, presets included (owner,
  2026-12-25).
  Cells (agreed 2026-12-25): Return on a step cell types an exact value into that step only.
  New presets are made only in the preset drawer, with `^`; Return there edits the selected
  preset.
  Clearing (agreed 2026-12-25): Backspace on a cell clears that step back to the lane
  default. Holding Backspace while hitting step keys clears those steps in the cursor's
  lane. Backspace in the drawer deletes the selected preset.
  Groups (owner, 2026-12-25): a group's editor stacks its voices with their lanes; it opens
  collapsed by default (one velocity row per voice, the drum overview). Tab expands. In the
  collapsed view the step keys act on the voice under the cursor. Right slice: the group's
  driver list. Properties: the group's name. Voices keep their own loop settings, reached
  through their rows (agreed 2026-12-25).
- Pattern assembly (owner, 2026-12-25): the loop list is an ordered list with groups and
  their voices, starting with `°`. Loops have no book, so `^` opens a small choice overlay:
  new loop, new group, or library (browses loop and group templates). The new element goes in below the highlight and opens in
  its editor. A choice overlay is small and not a sub-screen, so it keeps its own size.
  With the cursor on a group or one of its voices, "new loop" adds a voice to that group below
  the highlight; "new group" starts a separate group after it (agreed 2026-12-25).
  Mute and solo (agreed 2026-12-25): two narrow columns M and S in the loop list; Return on a
  cell toggles it.
  Right slice: the 4 x 4 pattern matrix (Return opens it). Properties: name, length, swing,
  home scale (agreed 2026-12-25, good for now).
- Rig screen (agreed 2026-12-25): an ordered list of instruments starting with `°`. `^` adds
  an instrument below the highlight (no book, no overlay). Return opens its settings: name,
  port, channel, mono/poly, drum map, tune by pitch bend, bend range. Backspace deletes it.
  The project's properties list three rig rows (agreed 2026-12-25): rig (Return opens the rig
  screen), store rig in library, open rig from library.
- Home screen (owner, 2026-12-25; replaces "the home screen is the project screen"): a real
  home screen above all projects, where a project is loaded. The project screen exits to
  home. The system holds several projects.
  Content for now (owner, 2026-12-25): only the project list. Arrows select, Return opens,
  `^` creates a project (with the default rig), Backspace deletes; Esc does nothing at the top.
- 16 steps first (owner, 2026-12-25): the reworked interface is built for a 16-step
  sequencer, designed so that 32 steps can be added later without complication. Both senses
  (owner, 2026-12-25): loops hold at most 16 steps for now, and the editor and step keys show
  a 16-step window. 32 later means longer loops seen through that window.
- Key roles, the same on every screen (owner, 2026-12-16, for the workflow and UI milestone):
  - `^`: new. Creates whatever can be created in the current context. On assembly screens it
    opens the child book, whose "new" creates (2026-12-25). In preset lists it
    creates a new preset (today Return does that); Return edits the selected preset's value.
  - Open: whether `^` also adds an existing element to a chain or song (today F1 Add).
  - Return: deeper. Open, edit, enter.
  - Esc: back. Leave, close.
  - Del: delete, clear. Moved to Backspace (2026-12-25); Del now toggles the loop.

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

- **No backward compatibility in early development** (owner, 2026-12-25): older state files,
  library files and test data need not load. No conversion code; old state can be dropped.
- **Coding rules** (owner, 2026-12-25), inspired by Holzmann's "Power of Ten" (NASA JPL, 2006).
  Guidance, not law. They apply to our own code; libraries (midir, serde) are outside them.
  - No recursion; tree walks (library copies, matrix feedback check) run iteratively with a
    depth limit.
  - Every loop has a fixed upper bound. Scripts (generators, note effects) run under a
    bounded budget, so a script can never freeze playback.
  - No memory allocation in the clock and playback path after start; fixed capacities
    declared as constants. The interface, editing, loading, saving and library allocate
    freely.
  - Functions at most about 60 lines; a few large key or drawing switches may run longer
    where one piece is clearer.
  - Assertions check real invariants (state file load, edits); no assertion quota.
  - Data at the smallest scope.
  - No ignored errors and no panics in the engine (no `unwrap` or `expect` outside start-up):
    on stage a wrong value beats silence.
  - No macro tricks; derive macros (serde) are fine.
  - Built-in drivers, generators and effects are plain variant lists, no function pointers.
    The script interpreter is the one dynamic part.
  - Zero warnings; Clippy with a chosen set of strict lints runs as a gate in the deploy
    script.
- **Big rewrite** (owner, 2026-12-25): model.rs and ui.rs are rewritten on the new design; the
  sequencer keeps its timing core (anchor-based tick math, fixed timed queue, voice arrays
  allocated once) and is reworked around it. Points: compatibility code deleted; focus,
  clipboard, default loop markers, the Euclid mode and the event lane removed; loops hold an
  ordered lane list with declared kinds; the interface is a level plus an overlay stack with
  universal keys in one place; one declared field table for properties, lane settings and
  the rig; books as ID-keyed stores with pages as named lists; names follow the glossary;
  ui.rs split per level and overlay; coding rules applied (Clippy gate in deploy).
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
- Chain list editing (built 2026-12-10, from the Notes): on the chain screen F1 Add inserts
  a pattern slot after the cursor (typed: b1, or 2.b1 for page 2), F2 Up and F3 Down move
  the entry, F4 Rpt repeats it; Del removes it as before. Verified by a test.
- Pi console (built 2026-12-10, from the Notes): 12 x 24 Terminus in
  /etc/default/console-setup, getty masked on tty1, engine started with `--tty /dev/tty1
  --keyboard auto` and the tty group. Root files now go through pi/root-install.sh (both
  overlay layers, read-only remount retried for up to two minutes). Verified on the Pi: engine
  active, tty1 opened, getty masked, card root back to read-only. Not verified: the picture
  (no monitor yet; the console is 80 x 30 without one), a keyboard (none plugged in; the
  engine looks for one only at start).
- Loop markers (decided and built 2026-12-10): chain entries are patterns or markers (loop in,
  loop out). Playback reaching a loop out goes back to the first pattern after the loop in
  before it and repeats until Space stops it; a loop with no pattern, or a loop out with no
  loop in, is ignored. A new chain gets loop in before and loop out after its patterns;
  appending a pattern (manager F4) puts it inside a closing loop out. Chain screen: F5 LpIn,
  F6 LpOt insert after the cursor; markers move, repeat and delete like entries. Files from
  before load unchanged (their chains have no markers and play once). The example project
  now plays its intro once and loops the rest (the copy on the Pi is the older one).
  Verified: 74 tests (loop playback, ignored markers, library copies keep markers, screen
  keys); on the Pi the saved project loaded. Not verified: looping by ear.
- Controller feedback fix (2026-12-10): the step LEDs and rings were resent only on a view
  change or reconnect, so a voice picked inside the group view (or a keyboard edit) left the
  PCR32 showing the previous loop. Now the engine recomputes the feedback every frame and
  sends only changes (`control::Mirror`, reset on reconnect). Verified: tests for the mirror
  and for the LEDs following the selected voice. Not verified: the PCR32 itself (its session
  had not reconnected after the deploy).
  - Follow-up: the PCR32 app showed only part of a hats loop. Found: midir opens the ALSA
    sequencer non-blocking, so a send the receiver cannot take fails, and the engine ignored
    the error while the mirror recorded the message as sent. Now the mirror records only
    delivered messages. Whether refused sends cause the missing LEDs is being measured from
    outside the engine (feedback dump on the Pi).

## 6c. Milestone 5: editing cleanup, live mixing, chain swing (approved 2026-12-11)
Scope (from the 2026-12-11 inbox and the Notes):
1. One Note parameter replaces Pitch and Drum. Its form comes from the instrument: a drum map
   offers the named sounds, otherwise scale degrees and octaves. Editor F-keys: F1 On, F2 Note,
   F3 Vel, F4 Len, F5 CC, F6 Evt, F7 Rtch. Saved presets and selections migrate on load.
2. Writing a note switches the step on; switching off keeps the note. Vel, Len and CC values
   do not switch steps on.
3. Step focus: the last hit pad follows preset cycling and Home/End live. Marked on screen and
   controller. Switching the parameter writes nothing. Ends on another pad, Esc, leaving the
   editor, or switching loop or voice. No timeout.
4. Settings boxes: F12 Set opens a framed box with the settings of the element shown. Up/Down
   pick a field, Return changes it, Esc closes.
5. Frames from box-drawing characters. The screen allows ASCII plus a declared set the Pi
   font has; the viewers decode UTF-8.
6. Live solo and mute: loop list F7 Mute, F8 Solo; editor F10 Mute, F11 Solo. Muted rows show
   M and are dimmed, soloed rows S. Solos add up, solo beats mute, a group header covers its
   voices, a muted voice chokes nothing. Not saved.
7. Chain swing 50 to 75. Pattern swing follows the chain (`-`) or is its own value; existing
   50 becomes "follows". A pattern played alone uses the chain in focus.
8. Cue marker: replaces the unsaved runtime cue. `-` inserts a cue marker before the playing
   pattern (saved with the chain). `.` and stop jump to the nearest cue marker before the
   position, else the chain start. Chain screen F7 Cue inserts one by hand.
9. Key map cleanup. Every screen: F12 Set, lists F1 Add and F2 Del, Return changes the field,
   `^` enters, Esc back, Tab detail.
   - Home: F1 Patt, F2 Chan, F3 Song, F4 Rout. Set: mode.
   - Managers: unchanged.
   - Song: F1 Add, F2 Up, F3 Down, F4 Rpt. Set: name, tempo, root, scale. Tempo belongs to
     the song (owner 2026-12-11); a chain or pattern played alone uses the song in focus.
   - Chain: F1 Add, F2 Up, F3 Down, F4 Rpt, F5 LpIn, F6 LpOt, F7 Cue. Set: name, swing.
   - Loop list: F1 Add, F2 Del, F3 Grp+, F4 Grp, F7 Mute, F8 Solo. Set: pattern name, length,
     swing, home scale.
   - Editor: F1-F7 parameters, F9 Voic, F10 Mute, F11 Solo. Set: the loop's name, dest,
     length, swing, choke, group, loop-wide note, and the way into its modulators.
   - Modulators: unchanged. Routing: F1 Add, F2 Del, F7 Rig+, F8 Rig>. Set: instrument name,
     port, channel.
10. Free grid cursor on managers: Up from the grid's top row reaches the page line (Return
    renames the page, Left/Right switch page); Down goes back into the grid.

**Status 2026-12-11: built and deployed; owner checks pending.**
- Choices made while building:
  - Data: a drum-mapped loop writes its Note into the drum lane, other loops into degree
    and octave. A fixed note left in a loop without a map still plays and shows as a note
    name; Del on the step clears it.
  - Loop-wide note (settings box): with a drum map Return cycles none, then each sound;
    without one it takes "degree" or "degree octave" (3 -1).
  - Step focus: Del plus a pad clears that step and ends its focus. An encoder push also
    takes the focus. The first Esc in the editor closes the drawer and ends the focus; the
    next Esc leaves. Opening the settings box closes the drawer.
  - The focused step's light on the controller blinks every 250 ms.
  - Mute silences a loop's notes; its CC lanes keep running. Solo and mute live in the
    pattern data but are never written to the state file.
  - Cue scope: the nearest cue marker before the position in the same chain. A pattern
    played alone has no chain, so `-` there says "play the song".
  - The header's "cue" shows where `.` returns to from the position.
  - Tempo: a song made new gets the tempo playing now. The controller's tempo knob changes
    the song in focus.
  - Settings box fields: Home mode (compose only so far); song name, tempo, root, scale;
    chain name, swing; pattern name, length, swing, home root, home scale; loop name, dest,
    length, swing, group, choke (voices only), note, modulators; instrument name, port
    (cycles), port typed, channel.
  - F10 and F11 show as "Mut" and "Sol": the F-key cell has room for five characters.
- Old files convert on load: project tempo moves to every song, pattern swing 50 becomes
  "follows chain", the preset selection drops Drum. The Pi's state was backed up first to
  /data/seq/state.before-m5.json.
- Verified: 85 automated tests on Windows (chain swing timing, mute/solo/choke, cue
  markers, old-file conversion, step focus, settings boxes, page line, song list, UTF-8
  frames through the viewer parser split at every byte). The Pi's own state file loaded in
  the new code before deploying. On the Pi: engine active, state loaded, outputs on the
  laptop port, root read-only; over the network the home screen shows the song tempo
  (86.0 BPM) and F12 draws the framed box as UTF-8.
- Not verified: the Pi console showing the frame characters (no monitor attached); the new
  seq-screen.exe and seq-remote.exe on the T480s; the blinking step light on the PCR32;
  mute, solo, swing and cue by ear.

## 6d. Milestone 6: Euclidean editing and hidden IDs (approved 2026-12-13)
Scope: the two agreed items in section 3, "Euclidean editing in the step editor" and "Element
references and names". Hidden IDs come first; the parallel patterns and library items in the
Inbox depend on them.

1. Hidden IDs.
   - Every pattern, chain and song gets an ID, unique within the project. The project keeps
     the next free number.
   - Chain entries, song entries, the song sequence, the play list and the focus point to
     IDs. The grid page and slot become only where an element is shown.
   - Moving an element between slots changes no reference.
   - Library: an imported element and its children get fresh IDs; their references inside the
     template are rewritten to them.
   - Old project files: on load, each element gets an ID and slot references become IDs. A
     test loads a file from before this change.
   - Messages and user lists name elements by name instead of slot (e.g. "chain verse").
   - Duplicate names are allowed. Naming an element with a name another element of the same
     kind already has flashes "name exists" on the message line.
   - The grid view stays.
2. Euclidean editing: as agreed in section 3. F8 in the step editor.

3. Adding by browsing (agreed 2026-12-13). Adding a pattern to a chain, or a chain to a song,
   was typed as a slot ("b1", "2.b1"). Now F1 Add opens a browser with pages as the path,
   like folders: first the list of pages, Return enters a page and lists its elements by name,
   Return on an element inserts it, Esc goes back one level and closes at the top. Up/Down
   select.

**Status 2026-12-13: built and deployed; owner checks pending.**
- Choices made while building:
  - IDs count per kind (patterns, chains, songs). A new element gets the highest ID in use
    plus one, computed when needed; nothing extra is stored.
  - Old files: an element gets the ID of the slot it sat in (page x 64 + slot + 1). An old
    slot reference reads as that same number, so no reference is rewritten. Library
    templates from before IDs get the same treatment when the library loads.
  - Slot names (a1, 2.b1) are gone from the screen and messages. A grid cell shows `*` above
    the name of the element in focus. Typed slot entry is removed.
  - The name warning reads "name exists: another pattern is called ..." in the error colour.
    Opening a library element whose name is taken warns the same way.
  - Euclid figures follow Bjorklund's algorithm, as in Toussaint's Euclidean rhythms (3 of 8
    is x..x..x., 5 of 8 is x.xx.xx.). Rotation shifts the figure later.
  - Euclid mode opens with Steps = the loop's length and 4 pulses (fewer on a shorter loop).
    Pulses never exceed Steps. Encoder pushes on the controller set the field like step keys,
    and the step lights show the figure while it is dialled in.
  - Euclid writes steps 1 to the loop's length; steps after the loop's end stay as they were.
- Verified: 91 automated tests on Windows, among them: an old-format file (no IDs, slot
  references) loads and plays the same patterns; library import gives new IDs and keeps
  slot positions; moving an element keeps its references; the browser adds after the cursor
  and Esc steps back; duplicate names warn; Euclid figures (E(3,8), E(5,8), E(5,13)), the cut
  at the loop end, the light preview, Return and Esc. The Pi's own state.json was loaded with
  the new code before deploying: every chain and song resolved to the same patterns as the old
  slot references. On the Pi after deploying: state loaded, outputs on rtpmidid:Laptop; over
  the network the chain browser and the Euclid box opened and closed without changing
  state.json.
- Backups on the Pi: /data/seq/state.before-m6.json and /data/seq/library.before-m6.
- Not verified: Euclid and the browser by hand on the PCR32 and the laptop viewer; the
  Euclid pattern by ear. state.json is rewritten in the new format at the next edit's
  autosave.

## 6e. Milestone 7: chain timelines (approved 2026-12-13)
Scope: the section 3 items agreed on 2026-12-13: "Parallel patterns in chains", "Named pages
as categories" and "Library with children". The chain changes from a list into a timeline.

1. Song pattern grid.
   - A song setting "grid", in steps, default 16 (F12 on the song screen).
   - A new pattern and a new loop get the grid of the song in focus as their length.
2. Chain timeline model.
   - A chain holds placed blocks: a pattern ID and an absolute start step. A block is one
     appearance of a pattern (a DAW's clip); editing the pattern changes all its blocks,
     moving or deleting a block touches only that one. A block lasts its pattern's length.
   - Rows come from pattern pages: a block sits on the row of its pattern's page.
   - Markers (loop in, loop out, cue) sit at step positions. Several loop pairs still work.
   - The chain ends where its last block ends.
3. Playback.
   - Every row plays at once. On a row one block plays at a time: a block starting cuts the
     one before.
   - Across rows, per instrument, the block that started most recently plays; the others'
     loops for that instrument are silent until it ends.
   - A loop out jumps back to its loop in; a block that spans the loop in plays from its
     middle. `.` and the song end return to the cue, as today.
   - Swing: loop, then pattern, then chain, as today, per block.
   - A song plays its chains one after another, as today.
   - Jumping while playing (ö / ä) moves the song position by one grid cell, landing on the
     next step boundary as today. The header shows the chain and the cell, e.g. "verse 3/8".
4. Chain screen, top level (the grid).
   - Rows are pages, columns are grid cells of the song in focus. The cursor moves by cell;
     a block shows its pattern's name across the cells it covers.
   - F1 Add opens the add browser; the pattern lands at the cursor cell (snap to grid) or
     after the last block on its own row (snap to last). Delete and moves work in whole cells:
     Shift + Left/Right moves the block under the cursor by one cell, the cursor follows. F4
     Rpt places a copy of the block right after itself on its row. F2/F3 (up/down) go. Markers go
     on cell lines.
   - A block off the grid shows marked (e.g. ~).
5. Chain screen, one level deeper (F12 on a selected block): exact start step, offset from
   the grid line, snap end to grid, pause n steps. Markers can be placed off the grid here.
6. Import folders.
   - A library import puts its pages into a folder named after what was opened ("demo",
     then "demo 2" for a second import). The project's own pages stay at the top level.
   - The manager's page line and the add browser show the folder level; timeline rows read
     "demo/drums".
7. Old files: a chain list converts to a timeline with its patterns end to end, each on its
   page's row, and its markers at the matching steps. A test loads a file from before.

No open points left (2026-12-13).

**Status 2026-12-13: built and deployed; owner checks pending.**
- Choices made while building:
  - Per instrument, on equal start steps, the lower row wins.
  - At most 16 rows play. Rows past 16 show their label in red and stay silent, with a line
    saying so.
  - The chain ends at its last block's end or at a loop out after it, whichever is later. A
    loop out past the last block leaves a silent gap that still loops.
  - A new chain gets a loop in at step 0 and a loop out at its end. That loop out follows the
    end as blocks are added; a loop out anywhere else stays where it is.
  - F5, F6 and F7 set a loop in, loop out or cue on the cursor cell's line. The same key on
    the same line takes it away. Shift + Left/Right replaced the old F2/F3 moves.
  - In the add browser, Return adds at the cursor cell and Tab adds after the last block on
    the pattern's own row. The cursor goes to the new block.
  - F4 Rpt places a copy right after the block under the cursor.
  - A one-cell block shows only 3 letters of its name, so "pat1" and "pat2" look alike. The
    info line names the block under the cursor: "> pat2 at step 17".
  - `-` places the cue on the grid line of the playing cell.
  - The header reads chain, cell/cells, step and cue cell.
  - Block settings in the F12 box: block start, grid offset, snap end (Return moves the block
    so it ends on the next grid line), pause before. "Marker" appears when the cursor cell
    holds one, and sets its exact step.
  - Import folders are named after the template: "demo", then "demo 2". The manager's page
    line, the browser title and the row labels read "demo/drums".
  - Both older chain formats convert: slot references (before Milestone 6) and IDs
    (Milestone 6).
- Verified: 100 automated tests on Windows, among them: old chain lists in a file convert
  to blocks end to end with markers at their steps; rows play at once; a later block cuts
  the one on its row; per instrument the latest start wins and a tie goes to the lower row
  (the test fails when the tie rule is flipped); a loop out inside a block jumps back mid
  pattern; append places on the pattern's own row and the end loop out follows; jumps by
  grid cell and the cue on the cell line; the chain grid keys, markers, block settings and
  the folder level in the browser; the song grid sets the length of new patterns; import
  folders. The Pi's state.json was loaded with the new code in both the old and the
  Milestone 6 format: the chain resolved to intro then six grooves, loop 0 to 112. On the
  Pi after deploying: state loaded, outputs on rtpmidid:Laptop. The first Milestone 7
  engine saved state.json in the new format at its shutdown; the blocks match the old list.
  Over the network the chain grid, the cursor's block name and the browser showed and
  closed.
- Backups on the Pi: /data/seq/state.before-m7.json (no edits since 19:33, so it matches the
  last edited state), /data/seq/library.before-m7, and the Milestone 6 binary as
  /data/seq/engine/seq-engine.m6.
- Not verified: playback by ear through the VSTs (parallel rows, cuts, loop jumps mid
  block); the chain grid by hand on the PCR32 and on a real keyboard (Shift + arrows only in
  tests); the block settings box by hand.

## 6f. Milestone 8: the big rewrite, full architecture (build opened 2026-12-25)
Scope: everything agreed in section 3, the Inbox and Decisions up to version 2.74, built in
full on the rewritten model and interface. No conversion of old files (Decisions).

Build order, each part verified by tests before the next:
1. Model. Projects on disk (one file per project, home lists them); per project an ID-keyed
   store for songs, chains and patterns, books as pages of named ID lists; rig, presets,
   copies of scripts and Scala files. Chains with tracks, blocks at absolute steps and
   markers; songs and the song sequence with markers. Patterns with ordered loops and
   groups; loops with ordered lanes of declared kinds (note, velocity, length, CC, ratchet,
   system). Library system-wide, copies only. Default rig = library rig "default".
2. Sequencer. Timing core kept. Step evaluation in the agreed order: drivers, generators,
   pattern matrix, song matrix, combine (gains, lowest wins, clamp, mono/poly), output (CCs
   and pitch bend before note on), note effects. Markers obeyed by the playing level only.
3. Architecture parts: drivers (lists on loop, group and lane; on/off switch; song drivers
   sd1..sd8), generators, note effects, the 4 x 4 and 8 x 8 matrices with feedback refusal on
   edit and on write, system lanes with value and trigger SCs, locks, value forms, Scala
   tuning by pitch bend.
4. Interface: home, levels, overlay stack, universal keys, the vertical chain assembler,
   loop and group editors, F12 properties, right slices, rig, library access, playhead.
5. Controller: encoders and lights on the cursor's lane, 16 steps.
6. Deploy to the Pi; the old state is kept as a backup file and not loaded.

Defaults for parts not designed in discussion (for owner approval):
- Scripts: drivers, generators and note effects are built-in types in M8, listed in the
  library like scripts. A user script language and its interpreter come later; the bounded
  budget rule applies then.
- Drivers: step (length, restart on/off), Euclid (steps, pulses, rotation, restart), clock
  divider (divide or multiply the step rate), remix (seeded: plays loop steps in a shuffled
  order, repeats and reverses, bursts of 1..8 hits per step through the timed queue; on
  release the step clock resumes where it would be).
- Generators: LFO (today's modulators carried over), randomizer (seeded value in a range),
  Turing Machine (bit loop, length, change probability). Each outputs -1..1, added to the
  lane's value scaled by depth with an offset, as today's modulators; advance on step or on
  pulse.
- Note effects: echo (time, repeats, velocity drop, pitch step), chance (drop probability),
  chord (scale degrees added above), transpose (degrees), arpeggiator (spreads a step's
  notes over the step, holding them until the next notes).
- Matrices: overlay grids of crossings -1..1. A lane's sends and takes (bus and gain) sit in
  the loop's right-slice "matrix" overlay.
- System controllers: every numeric field of the declared field table is an SC, so the
  field table is the SC registry (tempo, swings, driver switches and settings, generator
  settings, effect settings, matrix crossings). Triggers: reseed per generator. Locks end
  when the writing block stops.
- Scala: .scl files in the library import folder; a song's scale picks a built-in scale or
  a project copy of a .scl; "tune by pitch bend" with a bend range per instrument, mono.
- Storage: /data/seq/projects/<name>.json, /data/seq/library/ as now, last open project
  remembered.

Built 2026-12-25. Verified: 29 tests (playback timing, markers, tracks, tempo locks, storage,
library, interface key paths), zero Clippy warnings (now a deploy gate), a key-driven run on
the laptop and on the Pi (worst lateness 1.15 ms, slowest frame 3.3 ms). Not built: the
demo project example; the user script interpreter (later, as planned).
Choices made during the build, for owner review:
- Chain: Shift + Up/Down moves a block one step in the expanded view, one song-grid unit in
  the condensed view.
- Loop out set on a line marks the end of that line.
- A tempo written by a system lane takes effect from the step that writes it.
- The preset drawer sits in the editor's right slice below the parts and lists the selected
  function's presets: Return edits, `^` adds, Backspace deletes.
- A step key writing the value a step already holds clears that step.
- Editors: Backspace on a lane label deletes the lane; `^` on a group's title adds a voice.
- Loop properties "note" is the note lane's default (the loop-wide note).
- Lane settings: default, own drivers, "follow loop drivers". Matrix links: one take per lane.
- Velocity signs use the ASCII fallback: the Pi's Terminus font has no `▓` (checked).
- Controller: in the editors the 16 encoders act on the cursor's lane; push toggles a note
  step's gate, or sets and clears a cell.
- Deploy: the old state and library were moved aside (state.before-m8.json,
  library.before-m8); the library rig "default" holds track1-track4 on Laptop, channels 1-4.
Found on the Pi, not fixed (existed before): no keyboard was found; the card root's
read-only remount took over five minutes after this deploy wrote a unit.

Follow-ups, 2026-12-25 (owner requests after the first check):
- tty1 permission: a masked getty leaves /dev/tty1 root-only at every boot. The engine unit
  now sets it (`ExecStartPre=+/bin/chmod 620 /dev/tty1`); the deploy no longer does. Verified
  after a reboot.
- F-key row: twelve fixed slots of seven columns, each label above its key ("1On", "6Rtch").
  Slots without a function stay empty; F12 shows "props". The selected preset shows only in
  the right slice, marked `>`.
- Library: rig "default" is the test setup: drums (Laptop, ch 10, poly, Sub Analog Drums map
  of 17 sounds), bass (Laptop, ch 2, mono), lead (Laptop, ch 3, poly). The old track1-track4
  rig is "tracks".
- Drum maps on F2: on a loop whose instrument has a drum map, F2 cycles the map's sounds
  instead of the Note presets, and step keys write the sound's MIDI note. The right slice
  lists the map. Steps show the sound's name cut to three characters; typed values take a
  name or a MIDI note; encoders turn a drum note through 0..127. A new loop or voice on a
  drum instrument, and a loop whose destination changes to one, gets the map's first sound
  as its note default unless the default already plays a sound of the map. Known gap:
  changing back to a melodic instrument keeps the drum note as the default degree.

Rest of the agreed scope, built 2026-12-25 (owner: "build whats left"). Choices for review:
- Feedback refusal on write: a crossing counts as connected when it is set, or when a system
  lane may open it (an absolute or difference value other than 0, or a generator or take on
  that lane; a multiplier keeps 0 at 0). Any loop edit that closes a loop is undone with
  "refused: that feeds a matrix back into itself". Playback keeps its bounded passes.
- Remix: a jump either shuffles, repeats the step before, or mirrors the step (a run of
  mirrored steps plays backwards). Resuming where it would be was already true: the driver
  keeps no state, so steps without a jump play in place.
- Tune by pitch bend plays mono, on poly instruments too (one bend per channel); drums stay
  as they are.
- Import folders: song and chain templates now record each element's page. An import puts
  its elements under a folder of its own ("demo/drums", then "demo 2/drums"); pages missing
  a name become "main". A single pattern template has no children and goes on the main page.
- The off-screen playhead arrow shows on the project and song lists too.
- Loop properties "group" is a choice: none, then the pattern's groups. Into a group: the
  loop becomes its last voice and keeps its own drivers. Out of a group: it becomes the item
  after the group and gets a step driver if it had none. A move clears the choke number; the
  editor follows the loop.
- Demo project: `cargo run --example demo_project -- DATA_DIR` writes projects/demo.json
  (A minor, 122 BPM; drums with the Sub Analog Drums map, mono bass, poly lead on Laptop;
  patterns intro, groove, lead, break; chain "demo" with loop in after the intro). Installed
  on the Pi. From the chain screen it loops; from the song screen the chain's markers are
  ignored (markers by level), so it plays once.
- Dropped from the not-built list after rereading the design: Tab on project, song and
  pattern screens (no role agreed); several takes per lane (not required); SC ramps and
  CC-SC conversion (both go through generators and the matrix, as designed).

- Send for learn (owner, 2026-12-25): CC lane settings have a row "send for learn". Return
  sends the lane's controller once, with the lane's default value, to the loop's instrument
  and channel, playing or not; the info line confirms ("sent CC 74 = 64 to bass ch 2"). For
  synths that learn only from a change: change the default and send again.

- Velocity signs (owner, 2026-12-25): eight bar heights `▁ ▂ ▃ ▄ ▅ ▆ ▇ █`, like a level
  meter, one per 16 velocity values (ASCII fallback `_ . , - = o O @`). Terminus lacks them
  (and `▓`), so pi/make-font.py builds a copy with the bars (lowest 1..7 eighths lit) and `▓`
  (seq-terminus24x12.psf, uncompressed, in /data/seq/fonts); the engine unit loads it on tty1
  (allowed to fail). seq-screen draws its cells from the same font file, pixel for pixel, so
  the emulator shows the panel's glyphs (Consolas lacked the bars); a test checks the font
  holds every character the screen may show. Found: the Pi had no display attached at boot, so tty1
  is a dummy console without a framebuffer; the patched font is untested on a real panel.

- Copy loops (owner, 2026-12-25): the pattern screen's `^` menu has "copy": the highlighted
  loop, voice or group is copied below it, auto-renamed (loop1 -> loop2; a group's voices
  too), and opens in its editor. Mute and solo are not copied.

- Console font (owner, 2026-12-25): Spleen 12x24 (2.3.0, BSD 2-clause) replaces Terminus,
  which the owner found ugly. pi/make-font.py adds the glyphs Spleen lacks (bars
  `▁ ▂ ▃ ▅ ▆ ▇`, `≠`) and writes pi/console-font.psf; the Pi loads it, seq-screen draws from
  it, the font test checks it.
- Notes built 2026-12-25:
  - Step cursor: the cell keeps its own colour (a dimmed one shows in white) on the darkest
    palette colour, blue; menus keep their cyan cursor.
  - A destination change between a drum and a melodic instrument resets the note default
    to the new instrument's default (first drum sound, or degree 1).
  - Empty cells show the lane default, dimmed; written values stay bright. Trigger lanes
    keep `·` (an empty trigger fires nothing).
  - F5 Rtch, F6 CC. The F-key order is its own list, separate from the order preset lists
    are stored in, so existing projects keep their presets.
- Actors and played values built 2026-12-25 (decided in 2.88-2.90):
  - The editor's lower third lists the actors. A line reads level, actor and its current
    value: drivers mark the one in charge and the step it plays, generators show what they
    add (percent of the lane's span), links show the lane's value. Matrix crossings that feed
    a take follow it, tagged pattern or song; song drivers a driver uses, tagged song.
  - In a group editor the group's drivers come first, then each voice's actors tagged with
    the voice's name.
  - `^` on the panel: a loop editor offers driver, generator, effect, link; a group editor
    offers group drivers. Return opens the actor; Backspace deletes it if it lives at the
    editor's level, else the info line names its level. The right slice holds only presets.
  - While playing, a step cell shows what it played last; a value actors moved shows in
    bright cyan. Velocity, length and controllers show clamped to their range, as sent.
    Stopped, cells show what is programmed. A latched value counts as moved.

Not built, needs design first: undo; the controller buttons other than the encoders,
start/stop, footswitch 1 and tempo; the user script interpreter (later, as planned).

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

## Changelog
- 2.91 (2026-12-25): Built the actors panel and played values in step cells.
- 2.90 (2026-12-25): Step cells show the last played value while playing.
- 2.89 (2026-12-25): Actors: `^` adds at the editor's level.
- 2.88 (2026-12-25): Actors: drivers, generators, effects and links move from the right slice to an actors panel in the editor's lower third, everything acting on the loop, tagged by level.
- 2.87 (2026-12-25): Console font Spleen 12x24 (pi/console-font.psf).
- 2.86 (2026-12-25): Notes built: step cursor colours, note default on destination change, empty cells show the default, F5 Rtch / F6 CC.
- 2.85 (2026-12-25): Notes: F5 Rtch, F6 CC.
- 2.84 (2026-12-25): Notes: every cell shows the value that plays; On stays in the note lane.
- 2.83 (2026-12-25): Notes: cursor cell colours, note default on drum/melodic destination change, empty cells show the default.
- 2.82 (2026-12-25): seq-screen draws from the Pi console font; font file uncompressed.
- 2.81 (2026-12-25): Velocity as eight bar heights; "copy" for loops, voices and groups in the pattern add menu.
- 2.80 (2026-12-25): Velocity shades `░ ▒ ▓ █` on screen; patched console font with the dark shade.
- 2.79 (2026-12-25): CC lane settings: "send for learn" sends the controller once for MIDI learn.
- 2.78 (2026-12-25): Rest of the agreed scope built (feedback refusal on write, remix reverse, mono bend tuning, import folders, playhead arrows, group moves, demo project); not-built list reduced to undesigned items.
- 2.77 (2026-12-25): 6f follow-ups: tty1 permission in the unit, fixed F-key slots, test rig, drum maps on F2; not-built list.
- 2.75 (2026-12-25): Build stage opened: Milestone 8, full rewrite; scope and defaults proposed.
- 2.76 (2026-12-25): Milestone 8 built and deployed; build choices and Pi findings listed in 6f.
- 2.74 (2026-12-25): Big rewrite decided: model and interface rewritten, sequencer timing core kept.
- 2.73 (2026-12-25): Coding rules inspired by the Power of Ten.
- 2.72 (2026-12-25): Value form is part of each CC and SC value, presets included; no lane setting.
- 2.71 (2026-12-25): Step F-keys and built-in presets; safe lane defaults, velocity default at least 1.
- 2.70 (2026-12-25): Events become trigger SCs in system lanes; the event lane type goes.
- 2.69 (2026-12-25): Firing events by hand dropped; Reseed in the generator overlay covers it.
- 2.68 (2026-12-25): Interface gaps closed: context, copy, pages, book delete, mode dropped, project name, preset sets, editor mute/solo, library housekeeping and import.
- 2.67 (2026-12-25): Focus dropped; home and rig screens delete with Backspace.
- 2.66 (2026-12-25): Pattern choice overlay gains "library" for loop and group templates.
- 2.65 (2026-12-25): "Store in library" row in every element's properties.
- 2.64 (2026-12-25): Book overlay offers "library" next to "new".
- 2.63 (2026-12-25): Group right slice: driver list; properties: name.
- 2.62 (2026-12-25): Group editor opens collapsed (one velocity row per voice); Tab expands.
- 2.61 (2026-12-25): Clearing with Backspace: cell, held with step keys, or a preset in the drawer.
- 2.60 (2026-12-25): Return on a cell types its exact value; presets are made only in the drawer with ^.
- 2.59 (2026-12-25): Return on a lane label opens its settings: driver list, default, CC value form.
- 2.58 (2026-12-25): Loop right slice: drivers, generators, effects, matrix connections; Euclid is a driver; loop properties listed.
- 2.57 (2026-12-25): ^ in the loop editor offers lane types; a CC lane asks for its number.
- 2.56 (2026-12-25): Step keys write the cursor's lane; F-keys jump to their function's lane and cycle presets.
- 2.55 (2026-12-25): Step keys 1–8 and Q–I for 16 steps; later the same keys on the visible window.
- 2.54 (2026-12-25): Loop editor: 3 characters per step; full value of the cursor cell on the info line.
- 2.53 (2026-12-25): Velocity shown as shade blocks (ASCII fallback); - for no value, off or zero.
- 2.52 (2026-12-25): Loop editor: all lanes as rows by default; Tab collapses to one velocity row per voice.
- 2.51 (2026-12-25): Step programming: F-keys select a function and cycle its main axis; - and + cycle further axes.
- 2.50 (2026-12-25): Pattern right slice: 4 x 4 matrix; properties: name, length, swing, home scale.
- 2.49 (2026-12-25): Shift + arrows move elements in ordered lists and blocks on the chain.
- 2.48 (2026-12-25): Loop list gets M and S columns, toggled with Return.
- 2.47 (2026-12-25): Inside a group, new loop adds a voice; new group goes after it.
- 2.46 (2026-12-25): Pattern: ^ opens a two-line choice, new loop or new group.
- 2.45 (2026-12-25): View follows the operation cursor; an edge arrow points to an off-screen playhead.
- 2.44 (2026-12-25): A playhead cursor joins the operation cursor.
- 2.43 (2026-12-25): Base interface first, shortcuts later; ö/ä jumps dropped.
- 2.42 (2026-12-25): New chains, songs and projects start without markers.
- 2.41 (2026-12-25): Marker column: [ loop in, ] loop out, > cue; dimmed when the loop is off.
- 2.40 (2026-12-25): Marker keys act on the cursor line; - and . freed.
- 2.39 (2026-12-25): Parked: a new key for the parameter second axis, for the editor discussion.
- 2.38 (2026-12-25): Marker keys: PgUp cue, PgDn jump to cue, Home/End loop in/out, Del toggles loop; Backspace deletes.
- 2.37 (2026-12-25): Markers on every time-ordering level; only the playing level obeys its markers.
- 2.36 (2026-12-25): Space plays the level you are on.
- 2.35 (2026-12-25): Chain tracks: rightmost wins on equal starts; the bottom-row Note is dropped.
- 2.34 (2026-12-25): Chain: empty lines past the end in grid units; expanded view marks covered steps with ! but allows inserts.
- 2.33 (2026-12-25): Chain: pauses by moving the cursor down past the end through empty lines.
- 2.32 (2026-12-25): Chain assembler: time runs down, step-number column, Tab expands to single steps, tracks setting for parallel columns.
- 2.31 (2026-12-25): Chain: ^ book pick lands at the cursor cell; snap to last dropped.
- 2.30 (2026-12-25): F-key row stays; shortcuts assigned at the end of development.
- 2.29 (2026-12-25): Nested overlays share one size and margin, each covering the one beneath.
- 2.28 (2026-12-25): Sub-screens are framed overlays with a margin, the rest dimmed; song properties fixed.
- 2.27 (2026-12-25): Free cursor crosses frame borders; song drivers and matrix opened from the right-slice list.
- 2.26 (2026-12-25): Layout: wide assembly area left, narrow command slice right, all containers framed; song drivers and matrix get own screens.
- 2.25 (2026-12-25): Project properties: rig, store rig in library, open rig from library.
- 2.24 (2026-12-25): Properties are not nested: one assembly and one properties per level; inside, Return/Esc.
- 2.23 (2026-12-25): Rig screen: ordered instrument list, ^ adds, Return opens settings, Del deletes.
- 2.22 (2026-12-25): Properties use standard navigation, F12 closes; rig lives in project properties.
- 2.21 (2026-12-25): Every level's main screen assembles; ^ opens the child book with "new"; F12 properties overlay on every level.
- 2.20 (2026-12-25): Ordered lists: ^ adds below the highlight; each starts with a ° row.
- 2.19 (2026-12-25): Home screen holds only the project list, with the universal keys.
- 2.18 (2026-12-25): Default rig = library rig named "default"; a real home screen loads projects, project exits to home.
- 2.17 (2026-12-25): New projects start with a copy of the library's default rig; routing file goes.
- 2.16 (2026-12-25): The project's instrument list is its rig; routing screen renamed rig screen.
- 2.15 (2026-12-25): No backward compatibility in early development; preset conversion dropped.
- 2.14 (2026-12-25): 16 steps means both: loop length limit and a 16-step editor window.
- 2.13 (2026-12-25): Tab stays; interface built for 16 steps, open to 32 later.
- 2.12 (2026-12-25): All F-key shortcuts cleared; universal navigation with arrows, Return, Esc, ^, Del; home is the project screen.
- 2.11 (2026-12-25): Books stay in project data; each is shown at the level that adds its elements.
- 2.10 (2026-12-25): New projects start with the built-in preset set; preset sets as library templates.
- 2.09 (2026-12-25): Presets belong to the project; old global presets copied in on load.
- 2.08 (2026-12-25): Projects copy the scripts and Scala files they use into their own tree.
- 2.07 (2026-12-25): Library is system-wide, reachable wherever elements are handled, not a project screen.
- 2.06 (2026-12-25): Rig keeps its name; rigs live in the library, no screen of their own.
- 2.05 (2026-12-18): Agenda: interface rework, then code design inspired by NASA coding rules.
- 2.04 (2026-12-18): Loop groups get a driver list; voices follow it by default.
- 2.03 (2026-12-18): Differences and multipliers apply to the own value; CC lanes get the same three forms.
- 2.02 (2026-12-18): SC locks end when their block stops; SC values absolute, difference or multiplier.
- 2.01 (2026-12-18): Tempo: a song setting that system lanes can write as an SC.
- 2.00 (2026-12-18): The tempo SC is owned by the song.
- 1.99 (2026-12-18): Same-type SC collisions: lowest wins.
- 1.98 (2026-12-18): System lanes hold system controllers (SC); same-type SCs merge; SC and CC drive each other.
- 1.97 (2026-12-18): Every setting reachable from system lanes, with CC-like ramping.
- 1.96 (2026-12-18): Note effects: loop insert chain, top to bottom, on/off switch; arpeggiator among them.
- 1.95 (2026-12-18): Song drivers sd1..sd8 that loops and lanes can list.
- 1.94 (2026-12-18): Drivers have an on/off switch; lowest switched-on driver drives; default one step driver.
- 1.93 (2026-12-18): Loop-breaker bursts; ordered driver lists per loop and per lane.
- 1.92 (2026-12-18): Inbox: note effects (echo) and the punch-in loop-breaker.
- 1.91 (2026-12-18): Modulators become generators; generators advance on step or on pulse; randomizer.
- 1.90 (2026-12-18): Generators advance on their lane's driver; Turing Machine generator as example.
- 1.89 (2026-12-18): Step evaluation order: drivers, generators, matrices, combine, output CCs before note on.
- 1.88 (2026-12-18): Lowest wins everywhere, with the reason; chain tie-break flip added to Notes.
- 1.87 (2026-12-18): Universal precedence: in mono collisions the lowest entry wins, for lanes and loops.
- 1.86 (2026-12-18): Several lanes per parameter, ordered, lowest wins in mono; instruments get mono/poly.
- 1.85 (2026-12-18): Pattern matrix 4 x 4, same rules as the song matrix, buses pin and pout.
- 1.84 (2026-12-18): Both in the loop confirmed; each pattern gets an internal 4 x 4 matrix.
- 1.83 (2026-12-18): Drivers and generator instances are children of the loop.
- 1.82 (2026-12-18): System lane matrix events are checked for loops on write.
- 1.81 (2026-12-18): Matrix is a child of the song; system lane events set crossings.
- 1.80 (2026-12-18): 8 x 8 matrix keeps loop refusal on edit.
- 1.79 (2026-12-18): Modulation matrix: fixed 8 x 8, in1..in8 and out1..out8, lanes send and receive with gain.
- 1.78 (2026-12-18): Generator scripts everywhere, instances in the pattern; modulation matrix lives in the song.
- 1.77 (2026-12-18): Inbox: loop drivers and generators assigned to lanes.
- 1.76 (2026-12-18): Scala tuning stays mono for now; MPE output set aside.
- 1.75 (2026-12-18): Idea: Scala files measured from a real instrument (gamelan).
- 1.74 (2026-12-18): Intent: Scala scales with unrestricted degrees, pitch bend tuning per instrument.
- 1.73 (2026-12-18): Euclid for melody marked provisional; the talk is to be revisited.
- 1.72 (2026-12-16): Return in a preset list edits the selected preset.
- 1.71 (2026-12-16): ^ creates new presets; ^ for adding to chain or song left open.
- 1.70 (2026-12-16): Key roles for the UI milestone: ^ new, Return deeper, Esc back, Del delete.
- 1.69 (2026-12-16): Euclid decoupled note list: discussion postponed.
- 1.68 (2026-12-16): Euclid figures are written once; live movement via the matrix later.
- 1.67 (2026-12-16): Euclid writes the shown parameter with its selected preset.
- 1.66 (2026-12-16): Euclid on the On lane overlays too; changes Milestone 6 behaviour.
- 1.65 (2026-12-16): Euclid on a lane overlays: steps between pulses keep their values.
- 1.64 (2026-12-16): Euclid for melody: all three uses wanted (any lane, layered, decoupled note list).
- 1.63 (2026-12-13): back to discussion; next milestone is a big workflow and UI milestone.
- 1.62 (2026-12-13): Milestone 7 built and deployed.
- 1.61 (2026-12-13): Milestone 7: jumps by grid cell; no open points left.
- 1.60 (2026-12-13): Milestone 7: block defined; Shift + arrows move a block by one cell.
- 1.59 (2026-12-13): Milestone 7: snap to last means after the last block on the row.
- 1.58 (2026-12-13): Milestone 7 proposed: chain timelines.
- 1.57 (2026-12-13): Agreed: library imports land in a folder per import.
- 1.56 (2026-12-13): Agreed: named pages as categories, nothing more.
- 1.55 (2026-12-13): Agreed: pause in steps; parallel patterns moved to section 3.
- 1.54 (2026-12-13): Agreed: song grid sets the length of new patterns and loops.
- 1.53 (2026-12-13): Agreed: grid-level chain screen, details one level deeper; general direction: lean main workflow.
- 1.52 (2026-12-13): Agreed: markers at step positions; grid-first workflow principle.
- 1.51 (2026-12-13): Agreed: across rows the latest start wins per instrument.
- 1.50 (2026-12-13): Agreed: chain rows come from pattern pages; same row cuts.
- 1.49 (2026-12-13): Agreed: placed patterns store absolute start steps.
- 1.48 (2026-12-13): Inbox: chain timeline, song pattern grid, append modes (in discussion).
- 1.47 (2026-12-13): Agreed: chains as song parts, intent only.
- 1.46 (2026-12-13): Milestone 6 built and deployed.
- 1.45 (2026-12-13): Build stage opened for Milestone 6.
- 1.44 (2026-12-13): Milestone 6: adding to chains and songs by browsing pages, then elements.
- 1.43 (2026-12-13): Milestone 6 proposed: hidden IDs, Euclidean editing.
- 1.42 (2026-12-13): Agreed: hidden IDs for references; names are labels; duplicate names warn.
- 1.41 (2026-12-13): Inbox: grid names not needed, pages as lists; library saves and loads with children.
- 1.40 (2026-12-13): Inbox: collision precedence is per instrument.
- 1.39 (2026-12-13): Inbox: both layering workflows stay; collision rule for parallel patterns.
- 1.38 (2026-12-13): Inbox: chains as song parts, parallel patterns in chains, named pages as categories.
- 1.37 (2026-12-13): Length per lane dropped.
- 1.36 (2026-12-13): Agreed: Euclidean editing on the step keys; Steps is the figure length only.
- 1.35 (2026-12-13): Agreed: modulation matrix direction, instant modulation with loop protection.
- 1.34 (2026-12-13): Inbox: Euclidean editing in the step editor.
- 1.33 (2026-12-13): Open question: modulation matrix feedback rule.
- 1.32 (2026-12-13): Inbox: modulation matrix (maybe, later): -1 .. 1 per crossing, auto range, any lane value to any other.
- 1.31 (2026-12-11): Milestone 5 built and deployed; inbox and notes cleared.
- 1.30 (2026-12-11): Milestone 5 scope approved; tempo moves to the song.
- 1.29 (2026-12-11): Build stage opened for Milestone 5.
- 1.28 (2026-12-11): Agreed: step focus rules.
- 1.27 (2026-12-11): Inbox: focused step follows preset cycling.
- 1.26 (2026-12-11): Agreed: solo and mute are live state.
- 1.25 (2026-12-11): Inbox: solo and mute per loop.
- 1.24 (2026-12-11): Agreed: writing a note switches the step on.
- 1.23 (2026-12-11): Agreed: one note parameter, its form from the instrument.
- 1.22 (2026-12-11): Inbox: character set; Drum vs Pitch contradiction.
- 1.21 (2026-12-11): Inbox: cursor rules; frames from box-drawing characters.
- 1.20 (2026-12-11): Inbox: loop settings in the editor, cursor and Return, framed masks.
- 1.19 (2026-12-11): Inbox: drum voice per loop.
- 1.18 (2026-12-11): Back to discussion; inbox for unsorted owner ideas.
- 1.17 (2026-12-10): Controller feedback follows every change.
- 1.16 (2026-12-10): Note: chain swing, inherited by patterns by default.
- 1.15 (2026-12-10): Loop markers in chains; cue marker stays open.
- 1.14 (2026-12-10): Notes built: chain list editing, Pi console.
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
