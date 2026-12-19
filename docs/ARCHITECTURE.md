# Architecture

> [!NOTE]
> The layout of vibez: the package and its modules, the rules that bind them, and the slices that add to them. Slices 1 to 3 are built: the pane shell, the player, and playlists. For the later slices this doc describes the agreed design, and the code will follow it.

---

> ### Table of Contents
> - [Package](#package)
> - [Modules](#modules)
> - [Rules](#rules)
> - [Key path](#key-path)
> - [Player boundary](#player-boundary)
> - [Playlists](#playlists)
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
  term.rs      terminal setup, restore, panic hook, input thread, signal thread
docs/          ARCHITECTURE.md and every doc that isn't the README
README.md      high level, getting started, license
```

Slice 1 creates `main.rs`, `lib.rs`, `cli/`, `config/`, `app/`, `shell/`, `screens/`, and `term.rs`. Slice 2 adds `model/` and `player/`. Slice 3 adds no top-level module.

---

## Modules

| Module | Owns | Never |
|---|---|---|
| `main.rs` | Argument parsing, the config load, the call that chooses the queue, and the choice between the TUI and a CLI command | Starts the TUI or a CLI command before the config loads |
| `lib.rs` | The library root that the binary calls into | No rule of its own |
| `cli/` | The clap definition, the help and version text, and non-UI commands, which are the playlist flags that print and exit | Imports ratatui or crossterm |
| `config/` | Settings, defaults, the TOML load, the config path, the default playlist folder, and the keymap type with its default table | Draws or touches the terminal |
| `app/` | Shared state, the `Action` enum, update, the event loop, the tag worker, and the playlist changes and reads the browser asks for | Draws anything itself |
| `shell/` | The pane tree behind the hypertile wrapper, the four modes, key lookup, the alert, and the border animation | Knows what a screen draws |
| `screens/` | One module per screen, the `Screen` enum, and each pane's view state | Touches the pane tree or mutates shared state |
| `term.rs` | Terminal setup and restore, the panic hook, the input thread, and the signal thread | No rule of its own |
| `model/` | Tracks, playlists, and tags as plain data, the tag read, the folder search, the playlist files and their folder, and the choice of the queue | Draws or plays audio |
| `player/` | The audio thread, the queue it owns, and the `Command` and `Event` enums | Imports ratatui, crossterm, `app`, `shell`, `screens`, or `config` |

`docs/` holds this file and every other doc. The README holds high level, getting started, and license only.

---

## Rules

The projects named below are the ones the research read.

- **One loop owns all state.** A sync loop reads one `Event` channel. The input thread and the player feed it, the signal thread feeds it on macOS and Linux, and the tag worker feeds it one track at a time. Nothing else mutates state or draws. There is no tokio. Helix, yazi, gitui, broot, and zellij each keep mutable state under one owner, and background work sends a message back to that owner. None of the five draws from a background task. Gitui and broot run a blocking loop, and Helix and yazi use tokio. vibez takes the blocking form.
- **The loop runs on any thread.** Media keys on macOS and Windows need the main thread. termusic, spotify-player, and Myx all take it for media keys, and Myx moves its player to a spawned thread to make room. The loop cannot assume the main thread.
- **Keys become actions.** A keymap keyed by mode turns a key into a value of the `Action` enum, and only `app` applies actions. The leader is a lookup mode inside the keymap, so no key-sequence state is kept. The user still sees four modes. Zellij binds its prefix to a mode switch with no sequence state, and vibez does the same. Helix keeps a trie with pending keys instead. Gitui compares raw keys inside each component.
- **The keymap has the config's type.** Keys stay hardcoded for now, as a default table of the type a config file fills later. Helix, zellij, yazi, and gitui merge user keys into defaults of one type. Myx matches raw key codes in its input code and has no keymap type, so a later remap has nothing to fill.
- **Screens are an enum.** A `match` picks the screen, with no trait objects. Each pane holds its own view state for each screen. A screen reads shared data by reference and returns actions. A ratatui maintainer recommends an enum of screens over virtual dispatch in a forum thread on multiple screens, and the demo2 example keeps per-tab state as plain fields. Helix, broot, gitui, and zellij return a value that the owner applies instead of reaching into shared state. Yazi went the other way in 2025 and gave every command the full state.
- **Each pane has its own cursor and scroll.** Two panes can show one screen, and each keeps its own cursor and scroll over shared data. Helix keeps cursors in a map on the shared document, keyed by view, and closing a view has to clean that map. Yazi, broot, and zellij keep view state inside the pane. vibez takes the second form, so closing a pane drops its state with it.
- **A pane has a minimum size.** No pane is smaller than 14 columns by 5 rows, borders included. `MIN_WIDTH` and `MIN_HEIGHT` in `shell/panes.rs` hold the two numbers. That is the now-playing mockup at padding 0, and the minimum doesn't grow with `[pane] padding`. Padding comes off inside the pane, so a padded pane of the minimum size has less room, and its screen draws what fits. `shell` refuses a split or a resize that would leave a pane smaller. A terminal too small for the pane tree shows `terminal too small` and nothing else.
- **Overlays draw in a fixed order.** Panes come first, and then the alert. There is no layer stack. Typed text is not an overlay. It goes in the header line of the playlist browser, inside the pane. Yazi draws its overlays in a hand-written order, and demo2 draws its overlay after the root widget. Helix keeps a stack of overlay objects, and broot has none. Slice 1 has one overlay, so vibez takes the fixed order.
- **The player owns the queue.** The UI holds a handle, sends a command enum down, and gets an event enum back. Both enums are plain data, and the audio side raises "track ended". All six music players in the research keep audio off the drawing thread, and five send commands as a closed enum. No project in the research has the UI compute track end from elapsed time. termusic split its app into a server and a client in v0.7.11, and plain data lets the daemon slice add a socket the same way.
- **Config loads before the terminal.** `main` loads the config and only then starts the TUI or a CLI command. Gitui, helix, bottom, television, and yazi all parse config before they take the terminal. A bad file exits with an error, as it does in bottom and television, and the terminal is never touched. Helix and yazi print the error and run on defaults instead.

---

## Key path

1. **Input:** the input thread in `term.rs` reads a key event and sends it on the one `Event` channel. The loop acts on key presses only, never on releases.
2. **Lookup:** `app` takes the event. The keymap for the current mode turns the key into an `Action`. The leader is a lookup mode, so the next key is looked up in that mode's table. The keymap also holds one table for each screen. In normal mode, a key with no binding in the normal table is looked up in the table of the focused pane's screen. A key with no row there goes to that screen's `key` function, which returns actions. The playback keys are rows in the now-playing table, so they never reach that function. The browser's keys are rows in the playlists table. While a browser pane takes typed text, the lookup skips that table, so every key except `ctrl-c` and the leader reaches the browser's `key` function as text.
3. **Apply:** only `app` applies actions. Pane actions change the pane tree in `shell/`, and mode actions change the mode. A screen's actions change only what the screen owns, ask the shell for a pane change, or ask `app` for the rest. The browser asks `app` to change a playlist, to read a playlist again when its page opens, to play a list from one of its tracks, and to show an error. A playback action becomes a `Command` that `app` sends to the player.
4. **Redraw:** the loop in `app` calls the terminal handle's `draw` and passes the frame to one draw function in `shell`. `shell` draws the panes first and hands each screen its rectangle. Each screen draws inside that rectangle and reads the shared data and the settings by reference. The border animation dashes the focused pane's top and bottom edges in a non-normal mode. The alert draws last, over the panes, in the frame's bottom-right corner. It holds one text and the time it ends. A mode change puts the mode's name there for `[alert] duration_ms`, and a player error or a playlist change that fails puts its text there for `[alert] error_ms`. A new text replaces the one showing, and there is no queue. Going back to normal mode takes down the alert that is up, an error included. With `[alert] show_normal` on, normal mode's name replaces it instead. An alert of zero length never shows and replaces nothing. So with `[alert] duration_ms` at 0 no mode's name shows, and with `show_normal` on as well, going back to normal mode leaves the alert that is up in place until its own end. The box is never wider than the frame, and `shell` cuts a text too long for it at the right.
5. **Timers:** the loop waits on the `Event` channel with a timeout that ends at the nearest deadline, which is the alert's end or the next dash step. A dash step lasts `[animation] interval_ms`, which is 100 ms by default. With no deadline it waits with no timeout, so an idle vibez does no work. There is no tick thread. The playhead needs no timer in the loop, because the player sends a position event about four times a second while a track plays and none while it is paused or stopped.

---

## Player boundary

The UI holds a handle to the player. It sends a `Command` enum down and gets an `Event` enum back. Both are plain data, so no UI type crosses the boundary. Only `player` imports the audio crates.

- **Down:** the handle is a sender of `Command` values. `app` holds it and sends one command for each playback action. A test holds the other end and reads what `app` sent.
- **Back:** `player` never imports `app`. It takes a callback and calls it with each `Event`. `app` makes that callback send on the one `Event` channel, wrapped in the channel's player variant. Only `app` turns a player event into shared state, which holds the current track, the play state, the position, the volume, and whether the sound device is missing. A player error changes none of it. `app` hands the error's text to the alert in `shell`, and no screen draws an error.
- **The queue:** the player's queue holds paths. One function in `model` chooses the first queue: the playlist `--playlist` names, or else the command line's paths, or else the `[library]` folder. A folder search takes the files whose extension is in one list, which comes from the decoders the audio crate turns on. A file named on the command line is taken whatever its extension, unless it is a playlist file, which stands for its entries. `app` keeps the same list. When the player says a track is current, `app` takes its tags from the tag cache, and reads the file only when the cache doesn't hold them. Either way it then sends the track's path to the tag worker, and the worker's answer replaces the cached tags and the current track's. Now-playing never waits for that answer.
- **A new queue:** picking a track in the playlist browser sends `Load` with that track's whole list and then `Jump` with the track's place in it. `Jump` makes that track current and plays it from the start, and an index past the end does nothing.
- **Track ended:** the audio side raises it. A callback queued behind each track tells the audio thread, which moves on in the queue and plays the next track, or stops at the end of the queue.
- **A file that won't decode:** the player skips it and sends an error event. The text starts with the file's name and leaves out its folders, so the reason survives when the alert cuts it. The alert shows it for `[alert] error_ms`, which is 3000 ms by default, and zero shows no error at all.
- **The output:** the player starts on the default sound device. `app` starts it before it takes the terminal, so anything the driver prints while the device opens lands first. When the device can't be opened, the player sends a no-device event and then an error event, and it runs silent. The error shows once, in the alert. `app` records that in shared state for as long as vibez runs, and every now-playing pane then starts its first line with the `[symbols] silent` marker, which is `[no sound]` by default. An empty marker draws nothing. On the silent output a thread drains the audio at real-time speed, so the position and the end of a track behave as they do with a device. Each start of a track and each seek gets a drain thread of its own, and the thread before it ends with its player. No thread drains before the first play. The tests ask for the silent output directly. Three of them ask for it with three switches, as the rigged output. One switch stops it pulling audio, one raises a device's error on the path a real device's error takes, and one makes a track's source block while the output pulls on. The player takes the rigged output for a device, so it gives it up on a stall or a loss as it does a real one, and sends the no-device event. Without the switches the silent output never sends that event.
- **A device that fails:** the audio crate reports each error of the open device with a kind, and the player sorts the error by it. A change of the default output is no error. The stream moves to the new output and keeps running, so the player sends nothing. Only macOS reports that kind. On Windows the same change arrives as a stream that is no longer valid. A device that is not available counts as lost. Every other error reaches the screen as an error event that starts with `sound device:`. The player sends the same text at most once in five seconds, so a burst of one error shows one alert. A stalled device reports nothing, so the player counts the output's pulls of the audio. When a track plays and the output has pulled nothing for five seconds, the player takes the device for stalled. It counts those seconds in its own position ticks and not on the clock, so a laptop that slept and woke has stalled nothing. A slow read is no stall. On a share that hangs, the output's pull waits inside the read of the file, and a pull that has not returned shows that the output asked for audio. It adds nothing to the count however long it lasts. The position stands, the player keeps the device, and the track plays on when the read returns. A key that starts another track during the wait changes none of that. A device pulls every track on one thread, so nothing pulls the new track until the read returns, and the pull that waits counts for the whole output. A paused or stopped player shows no stall, and the player finds it once play resumes. Nobody has timed a slow device, so the five seconds are a guess at the safe side and may need tuning. The player gives up a device that is lost or stalled. It sends the no-device event and then one error event, drops the device, and runs silent. The error reads `sound device: lost, playing silent` or `sound device: stalled, playing silent`. The player keeps its state, so a playing track plays on with no sound from about where it was, and the marker shows as it does after a device that can't be opened. That happens at most once while vibez runs, and after it the player ignores what a device reports. The sound comes back only when vibez starts again. A stream that is no longer valid is not lost by itself, because on Windows the old stream can still be running. A stream that did die stops pulling, and the stall count finds it.
- **No command waits on the output:** the audio crate's seek waits for the thread that pulls the audio, and so does its append after a stop. A stalled device never pulls, so the player calls neither. Each start of a track and each seek plays on a new player of the audio crate, and the player drops the one before it. A seek opens the file again and seeks in it before anything pulls it, so a seek in a file that is gone is an error and the track plays on. Every key still answers on a device that has stalled.

The transport for the daemon of slice 7 is not yet decided. See [Not yet decided](#not-yet-decided).

---

## Playlists

- **The file:** a playlist is a file named `<name>.m3u8`. vibez writes it as UTF-8 with no byte order mark, one absolute path to a line, and `\n` line ends. It writes no `#EXTM3U` and no `#EXTINF` line, which is the plain form mpd and cmus write. A save writes a new file and renames it over the old one, so a write that fails leaves the old list as it was. A save of a playlist that is a link follows the link and writes to the file it names, and the link stays a link. vibez keeps only the paths of a file it didn't write, so a save drops that file's `#` lines and blank lines and makes every path absolute. A locked playlist is never saved, so its file stays as it is. An entry is a path, never a URL, and a path that isn't Unicode or that holds a line end is refused.
- **Reading:** vibez drops a leading byte order mark, takes `\r\n` line ends, and skips blank lines and lines that start with `#`. A relative entry is looked for first in the folder that holds the file. For a playlist that is a link, that is the folder of the file the link names. When no file is there and `[library] path` is set, the entry is looked for under the library folder, which is made absolute first, so a track has one path wherever it is listed. An entry found in neither place keeps its path in the playlist's folder, and the playlist that holds it is locked. A locked playlist opens and plays, and vibez changes none of its tracks, because a save would write that entry out as an absolute path that names nothing. The lock is worked out again at every read, so it lifts once the file is there. An absolute entry is never looked for, so a playlist whose only dead entries are absolute is not locked. An entry is absolute when Rust's standard library says its path is. On Windows that takes a prefix before the root, such as a drive or a share, so a line with a root and no drive, such as `\Music\a.mp3`, is a relative entry there. It is looked for in the same two places, where it takes no more than the folder's drive, and one found in neither locks the playlist. A file that isn't UTF-8 is an error that names the file. No specification covers this form of M3U. The nearest published text is RFC 8216 (HTTP Live Streaming) §4.1, Definition of a Playlist. The UTF-8 rule follows it, and so does the first place a relative entry is looked for. The library folder as a second place departs from it. That place is for a list whose entries are relative to a music folder, as mpd's are. A file that is missing stays in its list. Its row is grey in the browser, and playing it raises the player's error.
- **The folder:** `[library] playlists` names it, and vibez uses that path as written. Without the key it is `vibez/playlists` in the data folder, which is `$XDG_DATA_HOME`, falling back to `~/.local/share`, on macOS and Linux. On Windows it is `%APPDATA%\vibez\playlists`, beside the settings file. vibez makes the folder on the first write, and a missing folder means there are no playlists. Only the `*.m3u8` files in the folder itself are playlists. With no home folder and no key there is no playlist folder, so the flags exit with an error and the browser lists none.
- **Names:** the name is the file name without `.m3u8`. An empty name, a name that starts with a period, and a name that can't be a file name on all three systems are refused, and nothing is written. The Windows rules are the strictest, and they are in Microsoft's "Naming Files, Paths, and Namespaces", under Naming Conventions. A name that exists can't be made again or renamed onto. The one exception is another letter case of a playlist's own name. `mix` can be renamed to `Mix` on a file system that ignores letter case, where `Mix` already names that same file. Lists sort by name, as Rust orders strings.
- **The flags:** `--list`, `--show=NAME`, `--new=NAME`, `--add=NAME`, and `--delete=NAME` print and exit, and they take neither the terminal nor the sound device. `--playlist=NAME` starts the TUI with that playlist as the queue. No two of the six go together. `--new` and `--add` take each PATH the way the queue does, so a folder gives the audio files under it, and `--add` with no PATH is a usage error. The other four refuse a PATH. Each of those refusals is a usage error, with exit status 2 and clap's own text. Any other error prints `vibez:` and the reason on stderr, exits with status 1, and changes no file. The flags read a playlist's entries as the TUI does, and so does a playlist file given as a PATH, so each looks for a relative entry under `[library] path` too. `--add` on a locked playlist is such an error, and its reason reads `<name>: locked, a relative entry names no file`. A locked playlist file given as a PATH to `--new` or `--add` is one too, and its reason has the file's name in place of `<name>`, without its folders. One such PATH refuses the whole run, so `--new` makes no list and `--add` adds nothing, whatever other PATHs came with it. Given with no flag, the same file still opens as the queue and plays. `--show` on a locked playlist prints the paths vibez would play and exits with status 0. A closed pipe is no error. When the reader of `--list` or `--show` goes away, as `head` does, vibez stops printing and exits with status 0.
- **Shared lists:** `app` reads the playlist folder before the first frame, and it reads one playlist again each time the browser opens that playlist's page from the top page. The `[library]` folder is searched once, by the function in `model` that chooses the first queue, and `main` hands its files to `app`. `app` keeps both in the shared data. For each playlist the shared data holds the tracks and whether the playlist is locked, and one read of the file gives both. The library shows in the browser as a read-only list, and only when `[library] path` is set. A change made to a playlist's file outside a running vibez shows when that playlist is next opened, or when the browser next changes its tracks. A page that is already open waits for one of the two, because nothing watches the files and no timer reads them. The names are read once, at the start. A playlist file added to the folder shows at the next start, and one taken away keeps its row until then. A file added to the library folder shows at the next start too. A playlist that can't be read keeps its name in the browser, and opening it tries the read again. While the read fails, the alert shows the reason the file gives now, and no page opens. Once the file reads, the playlist opens. A playlist that read before and fails on an open gets the same. The shared data takes the reason, and a pane that had the playlist's page open goes back to the top page.
- **Tags:** a worker thread reads the tags of every listed track and sends each one back on the `Event` channel. The loop keeps them in a cache in the shared data, and a row shows its file name until its tags arrive. No tag is read on the loop's thread for a list row. The worker lives for as long as vibez runs. It reads the lists as they are at the start, and then each path `app` sends it on a channel of its own. `app` holds the sender, and a test holds the other end and reads what `app` sent. After it makes a playlist or changes one's tracks, `app` sends every path in that list that the cache lacks, so a track that came in after the start gets its tags. When the browser opens a playlist's page, `app` sends every path in that list once, in the list's order, whatever the cache holds, and each answer replaces the cached tags. So a grey row whose file turned up loses its grey, a row whose file went away turns grey, and a retagged file shows its new tags. A row keeps what it showed until its answer arrives. Opening the library sends nothing. The channel drops no repeat, so the worker reads a list's rows once for each open. Each time the player says a track is current, `app` sends that track's path, and the answer replaces the cached tags. So a file that was retagged while vibez ran shows its new tags once it plays. A retagged file that is only listed keeps its old row until it plays, a playlist that holds it is opened, or vibez restarts. Stopping a track and playing it again sends nothing. The worker also says whether a track's file is missing. It is when no file is at the track's path, and a folder there is no file. A missing track's label is grey, in the `[colors] list_missing` color, and it has that color without bold on the selected row. A file that is there and won't decode is not grey.
- **Changes:** the browser changes no list itself. It returns an action, and `app` asks `model` to write the file and then makes the same change in the shared data. Each change is written at once, so there is no save key and no unsaved state. A change to a playlist's tracks names one track, and `app` makes it in the list as the file holds it now. It reads the file again, makes the change, writes, and keeps the result in the shared data, so a track that `--add` wrote while vibez ran stays in the list. When the row no longer holds the track the browser showed there, `app` writes nothing, the shared data takes the file's list, and the alert says the list changed. A change to the tracks of a locked playlist is refused before anything is written, and the shared data keeps the list and the lock it had. The alert gives the reason, which starts with the playlist's name so the cause isn't cut off. A rename and a delete rewrite no entry, so both still work on a locked playlist. An add names the playlist the browser showed the track in, and the library has no name. The browser refuses the add at the `a` key when the track's row is grey and the shared data holds its playlist as locked. The alert gives that playlist's reason, and no pick page opens. The browser reads no file for this. It goes by the shared data, so the lock is as old as the playlist's last read, and the grey is as old as the worker's last answer for the row. `model` is the guard behind the key. At the pick it refuses a track with no file at its path while that playlist is locked, so the dead path goes into no other list, picked or new, even from a row the worker hasn't answered for. Nothing is written, and the alert gives that playlist's reason. A track of a locked playlist whose file is there still goes into another list, and so does a dead absolute path from a playlist that isn't locked. A write that fails changes nothing and shows its reason in the alert. After a change, and after a playlist is read again on an open, every pane's browser settles: a pane whose open list is gone or can't be read goes back to the top page, and a cursor past the end moves to the last row.
- **The browser:** one column that drills in. The top page lists the library and then the playlists. Enter opens a list's tracks, and for a playlist `app` reads the file again as the page opens, so the page shows the file as it is now. `a` on a track opens a page that picks the playlist it goes to, unless the track is a grey row of a locked playlist. The pick page lists the playlists as the shared data has them, and picking one is not an open. Each pane keeps its own pages, and each page its own cursor and find. A pane draws a header line, a blank row, and the list. The list has a sticky window, which moves only when the cursor comes within `[list] scrolloff` rows of an edge, and a scrollbar in the last column of the screen's rectangle when the list is longer than its rows. Text is measured and cut in terminal cells. Every glyph and list color is a key in the settings file.
- **Typed text:** a new name, a rename, and a find are typed in the browser's header line. There is no fifth mode and no overlay for text. `/` filters the page as you type, over a track's title, artist, and file name, or over a list's name. A find hides rows and never changes the list, so a track picked under a find still plays from the whole list.

---

## Import fences

Each fence says which module may import which crate:

- hypertile is imported only by `shell`.
- The audio crates, `rodio` and the crates under it, are imported only by `player`.
- `lofty` is imported only by `model`.
- `signal-hook` is imported only by `term.rs`.
- ratatui and crossterm never appear in `cli`, `model`, `player`, `main.rs`, or `lib.rs`.
- `player` never imports `app`, `shell`, `screens`, or `config`.
- `config` uses only ratatui's color type and crossterm's key types. The keymap needs the key types.
- `app` uses only the terminal handle and crossterm's event types. The terminal handle is the value `ratatui::init` returns, and `term.rs` makes it. `app` calls its `draw`, builds no widget, and writes no cell. `shell` and `screens` do all the drawing.
- `term.rs` owns terminal setup and the input thread, so it uses both crates freely.

`.github/fences.sh` checks the fences a grep can check. CI runs it, and it runs from the root of a checkout before a push. It reads only `.rs` files and cuts every `//` comment first, so a comment may name a fenced crate. A `//` inside a string literal that opens and closes on one line starts no comment, and the script leaves it. It counts a crate's name however the import is written: in a path, alone, renamed, or in braces. A `use` list wrapped over several lines is joined into one line first, so it reads the same as a short one. The script follows no rename, so it can miss a UI module that `player` reaches under another name or through `super`. Outside a `use` list it can also miss a path that is split across lines. A grep can't tell a terminal handle from a widget, so the fences on `app` are checked by reading.

---

## Around the code

- **Errors:** `anyhow` at the app level. Config errors keep their own text, because a test asserts it. All six projects in the research use anyhow at the application level and thiserror inside libraries.
- **Manifest:** a `rust-version` and a `[lints]` table. All six projects in the research declare an MSRV, and several set their lints in one central table.
- **Logging:** to a file and off by default. No slice has it yet. See [Not yet decided](#not-yet-decided). The research projects all log to a file and never to the terminal, and four of six leave logging off by default.
- **Panic hook:** `term.rs` installs it, and it restores the terminal. Every project in the research keeps its panic hook in one small named place. `term.rs` also undoes a terminal setup that fails part way, before the error returns.
- **Signals:** on macOS and Linux, a thread in `term.rs` turns SIGTERM and SIGINT into a quit event on the one channel. Either one ends the loop as the quit key does, so vibez restores the terminal and exits with status 0. SIGHUP and SIGQUIT keep their default action, because a hangup leaves no terminal to restore. The crate is `signal-hook`, a direct dependency on Unix targets only. The Windows build has no signal code.
- **Tests:** UI tests draw into ratatui's `TestBackend`. Timing passes into them as a value, so they never sleep. The player tests are the exception. A thread pulls the audio in real time, and the position and the end of a track come from it. Those tests wait on player events with a timeout, and they spend about seven seconds in all. Most of that is two tests that run side by side. The stall test waits out the five seconds before the player takes a device for stalled, and the slow source test keeps a source blocked for longer than that. No test opens a sound device. A test that needs playlists keeps them in a temp folder, and none reads the data folder. The full suite runs in under one minute.
- **CI:** `.github/workflows/ci.yml` runs on every push to `main` and covers macOS, Linux, and Windows. On Linux it installs the ALSA headers first, because the audio crates don't build without them. The research projects also run on pull requests. vibez has none, so the push trigger is the only one.
- **Releases, man pages, and completions:** later slices. The version lives only in `Cargo.toml` in all six projects in the research. Their releases come from a hand-written workflow on a tag, and several generate man pages from clap.

---

## Slices

vibez is built in seven slices, in this order. Slices 1 to 3 are built. What slices 4 to 7 add is a reading of each slice's feature, and each slice settles its own detail when it is planned.

| Slice | Adds |
|---|---|
| 1. Pane shell | `main.rs`, `lib.rs`, `cli/`, `config/`, `app/`, `shell/`, `screens/` with five placeholder screens, and `term.rs` |
| 2. Player | `player/` with the audio thread and its `Command` and `Event` enums, the audio crates, the "track ended" event, `model/` track data with the tag reader, the paths on the command line, the `[library]` folder, and the now-playing screen's content |
| 3. Playlists | `model/` playlist files and their folder, the six playlist flags in `cli/`, the player's `Jump` command, the shared lists and the tag worker in `app/`, and the playlist browser screen |
| 4. Tags | the track metadata screen, with tag editing and saving on top of the slice 2 tag reader |
| 5. Album art | the album artwork screen, drawn from the picture the tag reader reads |
| 6. Visualizer | the audio visualizer screen |
| 7. Background playback | the daemon, the transport between the UI and the player, media keys, and the media-control commands in `cli/` |

The tag reader comes in slice 2 because the now-playing screen shows the artist and the song name, and those come from the tags. It uses `lofty`, and it reads the text frames, the track's length, and the embedded picture. The ANSI and ASCII art phase is a slice of its own, and the table doesn't list it yet. It starts only after vibez reads album artwork, so it comes after slice 5.

---

## Not yet decided

- **The daemon transport.** Slice 7 needs a channel between the UI and the player. The plain-data boundary allows a socket, and no transport is chosen.
- **Where logs go.** Logging goes to a file and is off by default. The file's location is not set, and neither is the slice that adds it.
- **Album art drawing.** Half blocks only, or the pixel protocols some terminals offer.
- **The ANSI and ASCII art phase.** It is a slice of its own, after album art, and a large job. Its scope is not written down yet, and neither is its place among the later slices.
- **Slices 4 to 7 in detail.** Nothing says yet how the visualizer gets audio data, or which crates handle album art and the visualizer. The crate list is fixed for slices 1 to 3 only.
