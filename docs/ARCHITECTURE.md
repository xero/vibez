# Architecture

> [!NOTE]
> The layout of vibez: the package and its modules, the rules that bind them, and the slices that add to them. Slice 1, the pane shell, is built. For the later slices this doc describes the agreed design, and the code will follow it.

---

> ### Table of Contents
> - [Package](#package)
> - [Modules](#modules)
> - [Rules](#rules)
> - [Key path](#key-path)
> - [Player boundary](#player-boundary)
> - [Import fences](#import-fences)
> - [Around the code](#around-the-code)
> - [Slices](#slices)
> - [Not yet decided](#not-yet-decided)

---

## Package

One cargo package named `vibez`, with a library and a thin binary. There is no workspace.

Crates draw boundaries that the compiler checks. Helix and yazi use workspaces of many crates. Television, a project of roughly this size, uses one package with a library and a binary. vibez takes the single package, so its import fences are checked by CI grep and not by crate boundaries.

```text
src/
  main.rs      parse args, load config, pick the TUI or a CLI command
  lib.rs
  cli/         clap definition, help and version text, non-UI commands
  config/      settings, defaults, TOML load, config path, keymap
  model/       tracks, playlists, tags: plain data, no UI, no audio
  player/      audio thread: Command in, Event out, owns the queue
  app/         shared state, Action enum, update, event loop
  shell/       pane tree, modes, key lookup, alert, border animation
  screens/     one module per screen, a Screen enum, per-pane view state
  term.rs      terminal setup, restore, panic hook
docs/          ARCHITECTURE.md and every doc that isn't the README
README.md      high level, getting started, license
```

Phase 1 creates `main.rs`, `lib.rs`, `cli/`, `config/`, `app/`, `shell/`, `screens/`, and `term.rs`. The `model/` and `player/` modules arrive with the slices that need them.

---

## Modules

| Module | Owns | Never |
|---|---|---|
| `main.rs` | Argument parsing, the config load, and the choice between the TUI and a CLI command | Starts the TUI or a CLI command before the config loads |
| `lib.rs` | The library root that the binary calls into | No rule of its own |
| `cli/` | The clap definition, the help and version text, and non-UI commands | Imports ratatui or crossterm |
| `config/` | Settings, defaults, the TOML load, the config path, and the keymap type with its default table | Draws or touches the terminal |
| `app/` | Shared state, the `Action` enum, update, and the event loop | Draws anything itself |
| `shell/` | The pane tree behind the hypertile wrapper, the four modes, key lookup, the alert, and the border animation | Knows what a screen draws |
| `screens/` | One module per screen, the `Screen` enum, and each pane's view state | Touches the pane tree or mutates shared state |
| `term.rs` | Terminal setup and restore, the panic hook, and the input thread | No rule of its own |
| `model/` | Tracks, playlists, and tags as plain data | Draws or plays audio |
| `player/` | The audio thread and the queue it owns | Imports ratatui or crossterm |

`docs/` holds this file and every other doc. The README holds high level, getting started, and license only.

---

## Rules

The projects named below are the ones the research read.

- **One loop owns all state.** A sync loop reads one `Event` channel. An input thread feeds it, and the player and worker threads will too. Nothing else mutates state or draws. There is no tokio. Helix, yazi, gitui, broot, and zellij each keep mutable state under one owner, and background work sends a message back to that owner. None of the five draws from a background task. Gitui and broot run a blocking loop, and Helix and yazi use tokio. vibez takes the blocking form.
- **The loop runs on any thread.** Media keys on macOS and Windows need the main thread. termusic, spotify-player, and Myx all take it for media keys, and Myx moves its player to a spawned thread to make room. The loop cannot assume the main thread.
- **Keys become actions.** A keymap keyed by mode turns a key into a value of the `Action` enum, and only `app` applies actions. The leader is a lookup mode inside the keymap, so no key-sequence state is kept. The user still sees four modes. Zellij binds its prefix to a mode switch with no sequence state, and vibez does the same. Helix keeps a trie with pending keys instead. Gitui compares raw keys inside each component.
- **The keymap has the config's type.** Keys stay hardcoded for now, as a default table of the type a config file fills later. Helix, zellij, yazi, and gitui merge user keys into defaults of one type. Myx matches raw key codes in its input code and has no keymap type, so a later remap has nothing to fill.
- **Screens are an enum.** A `match` picks the screen, with no trait objects. Each pane holds its own view state for each screen. A screen reads shared data by reference and returns actions. A ratatui maintainer recommends an enum of screens over virtual dispatch in a forum thread on multiple screens, and the demo2 example keeps per-tab state as plain fields. Helix, broot, gitui, and zellij return a value that the owner applies instead of reaching into shared state. Yazi went the other way in 2025 and gave every command the full state.
- **Each pane has its own cursor and scroll.** Two panes can show one screen, and each keeps its own cursor and scroll over shared data. Helix keeps cursors in a map on the shared document, keyed by view, and closing a view has to clean that map. Yazi, broot, and zellij keep view state inside the pane. vibez takes the second form, so closing a pane drops its state with it.
- **Overlays draw in a fixed order.** Panes come first, then the alert, and later a text prompt. There is no layer stack. Yazi draws its overlays in a hand-written order, and demo2 draws its overlay after the root widget. Helix keeps a stack of overlay objects, and broot has none. Phase 1 has one overlay, so vibez takes the fixed order.
- **The player owns the queue.** The UI holds a handle, sends a command enum down, and gets an event enum back. Both enums are plain data, and the audio side raises "track ended". All six music players in the research keep audio off the drawing thread, and five send commands as a closed enum. No project in the research has the UI compute track end from elapsed time. termusic split its app into a server and a client in v0.7.11, and plain data lets the daemon slice add a socket the same way.
- **Config loads before the terminal.** `main` loads the config and only then starts the TUI or a CLI command. Gitui, helix, bottom, television, and yazi all parse config before they take the terminal. A bad file exits with an error, as it does in bottom and television, and the terminal is never touched. Helix and yazi print the error and run on defaults instead.

---

## Key path

1. **Input:** the input thread in `term.rs` reads a key event and sends it on the one `Event` channel. The loop acts on key presses only, never on releases.
2. **Lookup:** `app` takes the event. The keymap for the current mode turns the key into an `Action`. The leader is a lookup mode, so the next key is looked up in that mode's table. In normal mode, a key with no binding goes to the focused pane's screen, which returns actions.
3. **Apply:** only `app` applies actions. Pane actions change the pane tree in `shell/`, and mode actions change the mode. A screen's actions change only what the screen owns or ask the shell for a pane change.
4. **Redraw:** the loop in `app` calls the terminal handle's `draw` and passes the frame to one draw function in `shell`. `shell` draws the panes first and hands each screen its rectangle. Each screen draws inside that rectangle and reads shared data by reference. The border animation dashes the focused pane's top and bottom edges in a non-normal mode. The alert draws last, over the panes.
5. **Timers:** the loop waits on the `Event` channel with a timeout that ends at the nearest deadline, which is the alert's end or the next 100 ms dash step. With no deadline it waits with no timeout, so an idle vibez does no work. There is no tick thread.

---

## Player boundary

The `player/` module arrives in slice 2. The UI holds a handle to the player. It sends a `Command` enum down and gets an `Event` enum back. Both are plain data, so no UI type crosses the boundary. The audio side raises the "track ended" event. Only `player` imports the audio crates. The transport between the UI and the player is not yet decided. See [Not yet decided](#not-yet-decided).

---

## Import fences

Each fence says which module may import which crate:

- hypertile is imported only by `shell`.
- The audio crates are imported only by `player`.
- ratatui and crossterm never appear in `cli`, `model`, `player`, `main.rs`, or `lib.rs`.
- `config` uses only ratatui's color type and crossterm's key types. The keymap needs the key types.
- `app` uses only the terminal handle and crossterm's event types. The terminal handle is the value `ratatui::init` returns, and `term.rs` makes it. `app` calls its `draw`, builds no widget, and writes no cell. `shell` and `screens` do all the drawing.
- `term.rs` owns terminal setup and the input thread, so it uses both crates freely.

A grep in `.github/workflows/ci.yml` checks the fences a grep can check. A grep can't tell a terminal handle from a widget, so the fences on `app` are checked by reading.

---

## Around the code

- **Errors:** `anyhow` at the app level. Config errors keep their own text, because a test asserts it. All six projects in the research use anyhow at the application level and thiserror inside libraries.
- **Manifest:** a `rust-version` and a `[lints]` table. All six projects in the research declare an MSRV, and several set their lints in one central table.
- **Logging:** to a file and off by default. It arrives with the player slice. The research projects all log to a file and never to the terminal, and four of six leave logging off by default.
- **Panic hook:** `term.rs` installs it, and it restores the terminal. Every project in the research keeps its panic hook in one small named place.
- **Tests:** UI tests draw into ratatui's `TestBackend`. Timing passes in as a value, so tests never sleep. The full suite runs in under one minute.
- **CI:** `.github/workflows/ci.yml` runs on every push to `main` and covers macOS, Linux, and Windows. The research projects also run on pull requests. vibez has none, so the push trigger is the only one.
- **Releases, man pages, and completions:** later slices. The version lives only in `Cargo.toml` in all six projects in the research. Their releases come from a hand-written workflow on a tag, and several generate man pages from clap.

---

## Slices

vibez is built in seven slices, in this order. Only slice 1's modules are fixed. What slices 2 to 7 add is a reading of each slice's feature, and each slice settles its own detail when it is planned.

| Slice | Adds |
|---|---|
| 1. Pane shell | `main.rs`, `lib.rs`, `cli/`, `config/`, `app/`, `shell/`, `screens/` with five placeholder screens, and `term.rs` |
| 2. Player | `player/` with the audio thread and its `Command` and `Event` enums, the audio crates, the "track ended" event, `model/` track data with the ID3 decoder, the now-playing screen's content, and logging to a file |
| 3. Playlists | `model/` playlist data, the playlist flags in `cli/`, and the playlist browser screen |
| 4. Tags | the track metadata screen, with tag editing and saving on top of the slice 2 decoder |
| 5. Album art | the album artwork screen, drawn from the picture the decoder reads |
| 6. Visualizer | the audio visualizer screen |
| 7. Background playback | the daemon, the transport between the UI and the player, media keys, and the media-control commands in `cli/` |

The ID3 decoder comes in slice 2 because the now-playing screen shows the artist and the song name, and those come from the tags. It reads the text frames and the embedded picture. The ANSI and ASCII art work starts only after vibez reads album artwork, so it can't come before slice 5.

---

## Not yet decided

- **The daemon transport.** Slice 7 needs a channel between the UI and the player. The plain-data boundary allows a socket, and no transport is chosen.
- **Where logs go.** Logging goes to a file and is off by default. The file's location is not set.
- **Where tracks come from.** Nothing says yet whether vibez scans a music folder, takes paths, or both.
- **Playlists.** The file format and what the playlist flags do are open.
- **Formats beyond mp3.** Open.
- **Album art drawing.** Half blocks only, or the pixel protocols some terminals offer.
- **The ANSI and ASCII art phase.** It follows the reading of album artwork. Its scope is not written down yet, and neither is whether it is slice 5 or a slice of its own.
- **Slices 2 to 7 in detail.** Nothing says yet which module holds the now-playing content, how the visualizer gets audio data, or which crates handle tags, album art, and the visualizer. The crate list is fixed for slice 1 only.
