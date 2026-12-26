# Agent Instructions: vibez

## What This Project Is

vibez is a terminal mp3 player written in Rust for macOS, Linux, and
Windows. One person runs it in a terminal. The pane shell (`shell/`) owns the pane
tree, the four modes, the alert, and the border animation, and it
must never know what a screen draws. A screen (`screens/`) draws inside the rectangle
the shell hands it and reads shared app data, and it must never touch
the pane tree. Config code (`config/`) loads and checks the settings file. It may
use the UI kit's plain value types, such as its color type, the two
enums of `art` that `[art]` takes, and the two enums of `synesthesia` that
`[synesthesia]` takes, and it must never draw or touch the terminal. The module layout and the rules around
it are in `docs/ARCHITECTURE.md`.

The project is built in slices, and most of the spec is still open. The
layout in `docs/ARCHITECTURE.md` covers all seven slices. A slice that
isn't built yet has no rules beyond that layout. Don't invent them.

## Build and Test

Cargo fetches dependencies on its own. On Linux the audio crate needs
the ALSA headers before it builds, which are `libasound2-dev` on Debian
and Ubuntu. Nothing else needs an install step.

| Command | Action |
|---|---|
| `cargo build` | full build |
| `cargo test` | full test suite |
| `cargo fmt` | format (before marking any task done) |
| `cargo fmt --check` | format gate |
| `cargo clippy --all-targets -- -D warnings` | lint gate |
| `bash .github/fences.sh` | import fences, from the repo root |

`cargo clippy -D warnings` looks right and is wrong. Cargo rejects the
`-D` with "unexpected argument" and lints nothing. The lint flags go
after the `--`.

Capture the output of the full suite so you don't run it twice:

```sh
cargo test 2>&1 | tee /tmp/check.log
grep -E "test result|FAILED|error" /tmp/check.log
grep -A 10 "FAILED" /tmp/check.log    # on failure
```

### Running tests during iteration

`cargo test` is the umbrella. For one test or one family:

```sh
cargo test <test name>
cargo test --test <integration test file>
```

Always run `cargo test` and both gates before marking a task done.
Targeted commands are for iteration speed, not final verification.

## Code Style

- **Tabs, not spaces:** in every language that allows them.
  `rustfmt.toml` sets `hard_tabs = true`. YAML forbids tabs for
  indentation, so the CI workflow uses two spaces.
- **Unix line endings:** see `.gitattributes`
- **Terse over verbose:** inline conditionals, short variable names, no
  unnecessary intermediates
- **No comments that restate code:** comments explain _why_, not _what_
- **NEVER use emdashes or endashes:** rewrite the sentence or use
  different punctuation. Ranges use a regular hyphen.
- **Spec citations in source:** cite the section, and use `§` as the
  section symbol. Example: `// GNU Coding Standards §4.8.2, --help`
- **Exports are the public contract:** keep internal functions private.
  Mark `pub` only what callers outside the module need.
- **ASCII art header:** on every `.rs` file. See below.
- **Run `cargo fmt` before committing:** lint errors aren't the
  reviewer's problem.

### ASCII art header

Every `.rs` file opens with this art as `//` line comments, one comment
per line. Each of the file's first seven lines is `// `, two slashes and
one space, followed by one line of the art. Copy the art byte for byte
from this block and never retype it.

```text
 _____      ___ _________  _____      _______
_\    |____:_   \    __  \/   _//___ \\___   \_
\     |     /   |    !   /   _)    //    _____/
 \    :    /    |    |   \   |     |     |    |
  \       /:    |__  :    \  :     |     :    |
   \  __// |    /  \      /_       :       ___:
    \//     \\_/    \____// \\_____X0____//
```

---

## Architecture Constraints

These decisions are already made. Don't relitigate one without raising
it first.

- **UI kit:** `ratatui` with the `crossterm` backend. No other kit.
- **Pane tree:** the `ratatui-hypertile` core crate, behind our own
  wrapper module in `shell/`. Nothing outside the wrapper imports it. Never add
  `ratatui-hypertile-extras`; its keymaps and palette compete with our
  modes.
- **Pane sizes:** ratios. No pane is pinned to a cell count.
- **Modes:** normal, focus, resize, and move. A mode holds until Esc.
  Keybindings are hardcoded for now, except the leader.
- **Screens:** each pane shows one screen, and any screen can show in
  any pane. Two panes can show the same screen. Each pane keeps its own
  cursor and scroll over shared app data. Screens are an enum, matched
  with `match`, with no trait objects.
- **Player boundary:** the UI holds a handle to `player/`, sends it a
  `Command` enum, and gets an `Event` enum back. Both are plain data.
  Only `player` imports the audio crates.
- **Audio crate:** `rodio`, with its default decoders. Only `player`
  imports it or a crate under it. A `//` comment in any file may name
  one, because the fence script cuts `//` comments and no other kind.
- **Decoder crates:** `png`, and `zune-jpeg` with its default features off
  and only `std` on. Only `art` imports them or `zune_core`, the crate
  under `zune-jpeg`.
- **Tag crate:** `lofty`. Only `model` imports it.
- **FFT crate:** `rustfft`. Only `synesthesia` imports it.
- **Signal crate:** `signal-hook`, a direct dependency on Unix targets
  only, at the version crossterm already uses. Only `term.rs` imports
  it. SIGTERM and SIGINT quit the way the quit key does. A second signal
  of either kind, sent while vibez still runs, restores the terminal and
  ends vibez by that signal's default action. SIGHUP and SIGQUIT keep
  their default action, and Windows has no signal code.
- **One package:** one cargo package named `vibez`, with a library and a
  thin binary. No workspace.
- **One loop:** a sync loop reads one `Event` channel. Nothing else
  mutates state or draws. No tokio.
- **Keys to actions:** a keymap keyed by mode turns a key into a value of
  the `Action` enum, and only `app` applies actions.
- **Keymap type:** the default keymap has the type a config file fills
  later. Every key but the leader stays hardcoded for now.
- **Leader:** the leader is the one configurable key. `[keys] leader`
  picks it, spelled the way tmux(1) §KEY BINDINGS spells a key, and its
  default is `C-w`. A leader that any keymap table already binds is an
  invalid file, and so is one that a screen's `key` function takes with
  no row, such as `y` or `BSpace`. A ctrl or alt leader that macOS and
  Linux report as another key, such as `C-W`, is an invalid file too. In
  normal mode, the leader pressed twice goes to the open text input as
  one press of its key, and it does nothing anywhere else.
- **Arrow keys:** every row keyed by `h`, `j`, `k`, or `l` has its arrow
  key bound to the same action, and every row keyed by `J` or `K` has
  Shift+Down or Shift+Up bound to the same action, whatever the action.
- **Lists wrap:** a cursor that steps through rows wraps from the last
  row to the first and back.
- **Import fences:** the fence rules are in `docs/ARCHITECTURE.md`.
  `.github/fences.sh` greps them, and CI runs it. In short: hypertile
  only in `shell`; audio crates only in `player`; `lofty` only in
  `model`; `signal-hook` only in `term.rs`; decoder crates only in `art`;
  `rustfft` only in `synesthesia`; no ratatui or crossterm in `art`, `cli`,
  `model`, `player`, `synesthesia`, `main.rs`, or `lib.rs`; `player` imports
  no `app`, `shell`, `screens`, or `config`; `config` uses only ratatui's
  color type, crossterm's key types, the two enums of `art`, and the two
  enums of `synesthesia`; `app` uses only the terminal
  handle and crossterm's event types and draws nothing; `term.rs` uses
  both freely.
- **Config:** one TOML file. A missing file means defaults, except the file `--config` names, which must
  exist. An invalid
  file or an unknown key exits with an error before the terminal is
  touched. `main` loads the config before it starts the TUI or a CLI
  command.
- **Config path:** on macOS and Linux,
  `$XDG_CONFIG_HOME/vibez/settings.toml`, falling back to
  `~/.config/vibez/settings.toml`. Never `~/Library` on macOS. On
  Windows, `%APPDATA%\vibez\settings.toml`, and `XDG_CONFIG_HOME` is
  not read there.
- **Playlists:** a playlist is a file named `<name>.m3u8`, UTF-8 with
  no byte order mark, one absolute path to a line, and `\n` line ends.
  vibez writes no `#EXTM3U` and no `#EXTINF` line. Only `model` reads
  and writes playlist files. In the TUI, only `app` asks it to change
  one. vibez never rewrites a playlist that holds a relative entry
  that names no file.
- **Playlist folder:** `[library] playlists` when it is set. Otherwise
  `$XDG_DATA_HOME/vibez/playlists`, falling back to
  `~/.local/share/vibez/playlists`, on macOS and Linux, and
  `%APPDATA%\vibez\playlists` on Windows. No test reads or writes the
  real data folder.
- **Library folder:** `[library] path` when it is set. Otherwise `Music`
  in the home folder when that is a folder, and no library when it
  isn't. `config::load` fills that default in, and it expands a leading
  `~` to the home folder in both `[library]` paths and in the file
  `--config` names. A path expands only when its first part is exactly
  `~`, so `~name` stays as written, and `~\` expands on Windows only. A
  default that can't be read is no library either, and vibez starts with
  an alert that gives the reason. A written `path` has to name a folder
  that can be read, and one that doesn't is an error when the queue
  comes from it. No test reads the real home folder.
- **Typed text:** a name or a find is typed in the header line of the
  playlist browser, and a tag's value is typed on its field's row on the
  tag screen. There is no fifth mode and no overlay for text.
- **Tag writes:** only `model` writes a tag, and only to an mp3. In the
  TUI, only `app` asks it to. A save goes to a copy beside the file, and
  the copy is renamed over the file once it reads back right. vibez
  never rewrites a music file in place.
- **CI:** `.github/workflows/ci.yml` runs the gates and the tests on
  macOS, Linux, and Windows. A change that only works on one of them
  is not done.
- **Git:** this is a personal project with no pull requests. Work lands
  as commits on `main`. No commit carries a `Co-Authored-By` trailer.
- **No mouse:** not in this phase.
- **Research folder:** `research/` is ignored by git and is local
  reference only. Never import from it or depend on a path inside it.
- **Docs:** `docs/` holds every doc except the README. The README holds
  high level, getting started, and license only. Other docs are
  cross-linked from the README or found in `docs/`. The module layout is
  in `docs/ARCHITECTURE.md`.
- **Generated paths:** `target/` holds build artifacts. Don't create or
  edit them by hand.

---

## Tests

Keep tests few while the spec is still moving. Write a test where it
proves a behavior someone asked for, and stop there. The full suite must
run in under one minute.

UI tests draw into ratatui's `TestBackend` and never open a real
terminal. No test opens a sound device or plays a sound. The player
tests run on the player's silent output.

---

## Authoritative Sources

- **`--help` and `--version` content:** GNU Coding Standards §4.8.1,
  --version and §4.8.2, --help. They fix what the output must hold, and
  they define no layout for the option list.
- **`--help` layout:** the help2man manual, chapter 3, --help
  Recommendations. The help text is written to be what help2man
  expects, and clap still does the parsing.
- **License line:** xero's own line replaces the copyright and license
  lines that §4.8.1 asks for. It sits on one line. Never add a `(C)` or
  the word "Copyright" to it. Package files use their own fields:
  license `MIT` and author `xero harrison (https://x-e.ro)`.
  - In the README it reads exactly
    `Licensed MIT · MMXXVI · xero harrison · https://x-e.ro`.
  - In anything the program prints, and in man pages, it reads exactly
    `Licensed MIT . MMXXVI . xero harrison . https://x-e.ro`. help2man
    turns each `·` into `??` unless it gets a locale flag, so program
    output stays ASCII.
- **Departures from the GNU text:** vibez is not a GNU package, so
  `--version` leaves out the free-software and no-warranty lines of
  §4.8.1, and `--help` leaves out the "General help using GNU software"
  line of §4.8.2. Both are decided. Don't add them back.
- **Config file syntax:** the TOML specification.
- **Leader spelling:** tmux(1) §KEY BINDINGS, in the tmux manual page. It
  fixes the modifier prefixes and the special key names that
  `[keys] leader` takes.
- **ID3 tags:** the ID3 documents pinned in `research/id3/`, with their
  checksums in `research/id3/SOURCES.md`. They are id3.org's own texts:
  ID3v2.2.0 (`id3v2-00.txt`), ID3v2.3.0 (`id3v2.3.0.txt`),
  ID3v2.4.0-structure (`id3v2.4.0-structure.txt`), ID3v2.4.0-frames
  (`id3v2.4.0-frames.txt`), and the ID3v1 page (`ID3v1.txt`). ID3v2.2.0
  Appendix A holds the ID3v1 layout, and ID3v2.3.0 Appendix A holds the
  genre list. The tag code and its tests cite them by section, such as
  `ID3v2.4.0-structure §4.1.1`.

If a doc or a test contradicts one of these, the source wins. Flag the
conflict instead of resolving it silently.

---

## Definition of Done

A task is complete when **all** of these are true:

1. `cargo test` passes, with every test green
2. `cargo fmt --check` exits 0
3. `cargo clippy --all-targets -- -D warnings` exits 0
4. The full test suite runs in under one minute
5. You modified no existing test to make a new test pass
6. The implementation matches the authoritative source where one
   exists, not just the tests

---

## Raising an Issue

**Never guess. Never hallucinate a value, a spec behavior, or an API
decision.**

If any of these are true:

- You can't find an authoritative source for a value you need
- A test is failing and you can't tell whether the bug is in the
  implementation, the expected value, or your understanding of the spec
- Two authoritative sources contradict each other
- The task as written is ambiguous, and proceeding requires an
  assumption you aren't confident in
- You have made more than two failed attempts at the same problem
- Anything else where the honest answer is "I am not sure"

**Stop. Don't guess. Don't proceed. Raise an issue.**

Two failed attempts is the limit. The third is guessing. Create
`ISSUE.md` at the repository root:

```markdown
# Issue, [short title]

## Status
Blocked. Implementation work stopped at [file / function / test].

## What I was trying to do
[The specific task or step that hit the blocker]

## What I tried
[Each attempt, in order, with the result. Be specific: error messages,
wrong output values, what you expected instead.]

## Where I am stuck
[The specific question, ambiguity, or failure I cannot resolve.
If a spec section is involved, name it.]

## What I need from you
[The specific information, clarification, or decision that would
unblock me.]

## Relevant files
[Source files, test files, docs to look at]

## Relevant spec sections
[Spec sections that are ambiguous, contradictory, or inaccessible]
```

Stop all work and present the issue. A detailed issue that stops work
cleanly is far more valuable than a completed task built on a guess.

---

## When Stuck

Try these before you raise an issue.

- **Failing gate:** re-read the section of the authoritative source.
  Check each assumption independently.
- **Passing tests, wrong output:** verify that the expected values came
  from the authoritative source and not from the implementation. Run the
  input through an independent tool.
- **Conflict between files:** this file > task instructions > any other
  file. Raise the conflict; don't resolve it silently.
- **Uncertainty about a decision:** check the Architecture Constraints
  above. If they don't cover the decision, raise an issue. Don't decide
  on your own.
