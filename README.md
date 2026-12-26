# vibez

```
 _____      ___ _________  _____      _______
_\    |____:_   \    __  \/   _//___ \\___   \_
\     |     /   |    !   /   _)    //    _____/
 \    :    /    |    |   \   |     |     |    |
  \       /:    |__  :    \  :     |     :    |
   \  __// |    /  \      /_       :       ___:
    \//     \\_/    \____// \\_____X0____//
```

> [!NOTE]
> A cross-platform command line mp3 player written in Rust

---

## What it is

vibez plays mp3s in a terminal. It splits the screen into panes the way tmux does, and you drive it with modes the way you drive vim. Each pane shows one of five screens: now playing, track metadata, playlist browser, Synesthesia, and album art. Any pane can show any screen.

vibez is built in slices, and the first six exist. The panes, the modes, the alert, the border animation, and the settings file all work. The now-playing screen plays your files. The playlist browser lists your library and your playlists, plays a track from them, and changes the playlists. The track metadata screen shows the tags of the current track, and it edits and saves them. The album art screen draws the current track's cover as text art, and `m` and `M` change its style. Synesthesia is the visualizer. It draws the playing track's sound in seven modes and the same six styles, where `v` and `V` change its mode, `m` and `M` its style, and `o` turns its goniometer.

The design and the order of the slices are in [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md).

---

## Getting started

You need Rust 1.89 or newer. Cargo fetches everything else. On Linux you also need the ALSA development files to build, which are `libasound2-dev` on Debian and Ubuntu and `alsa-lib-devel` on Fedora.

```sh
cargo run -- PATH...
```

Each `PATH` is a file, directory of files, or a playlist. A directory is searched through its subdirectories for audio files. With no `PATH`, vibez plays the directory that `path` under `[library]` names in the settings file, and a `~/` at the start of that path is your home folder. With no `path` key it plays `~/Music`, and when that directory doesn't exist it starts with an empty queue. When vibez can't read `~/Music`, it starts with an empty queue too, and an alert gives the reason. A `path` you write yourself has to name a directory that vibez can read. When it doesn't, a vibez started with no `PATH` exits with an error. vibez starts stopped on the first track.

The playback keys belong to the now-playing screen, so they work in normal mode while its pane has the focus:

| Key | Action |
|---|---|
| `Space` | play or pause |
| `s` | stop and go back to the start of the track |
| `h`, `Left` | rewind 5 seconds |
| `l`, `Right` | fast-forward 5 seconds |
| `n`, `p` | go to the next or the previous track |
| `+`, `=` | raise the volume by 5 percent |
| `-` | lower the volume by 5 percent |

The playlist browser has keys of its own, and they work in normal mode while its pane has the focus. `j`, `k`, `Up`, and `Down` move, `Enter` opens a list or plays a track, and `/` starts a find. [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md#playlists) describes the browser.

The track metadata screen has keys of its own, and they work in normal mode while its pane has the focus. `j`, `k`, `Up`, and `Down` move the cursor, `Enter` opens the field under it, `w` saves, and `u` drops every unsaved edit. [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md#tag-screen) describes the screen.

Every command that isn't a screen's own starts with the leader. It is `ctrl-w` unless `leader` under `[keys]` in the settings file names another key, spelled the way tmux spells one, such as `~` or `M-a`. Press it, then one of these keys:

| Key | Action |
|---|---|
| `s` | split the focused pane into top and bottom |
| `v` | split the focused pane into left and right |
| `x` | close the focused pane |
| `n`, `p` | show the next or the previous screen |
| `f` | focus mode: move the focus to a neighbouring pane |
| `r` | resize mode: move the focused pane's dividers |
| `m` | move mode: swap the focused pane with a neighbour |
| `q` | quit |

A mode holds until you press `Esc`. Inside a mode, `h`, `j`, `k`, and `l` or the arrow keys pick the direction. `ctrl-c` quits from anywhere. While you type a name, a find, or a tag's value, press the leader twice to type its own character.

Settings are optional. On macOS and Linux vibez reads `$XDG_CONFIG_HOME/vibez/settings.toml`, or `~/.config/vibez/settings.toml` when that variable isn't set. On Windows it reads `%APPDATA%\vibez\settings.toml`. [docs/settings.toml](./docs/settings.toml) is an example file that loads as the defaults. It names every key and says in comments what each one takes. Pass `--config=FILE` to read another file, and run `vibez --help` for the other options.

---

## License

Licensed MIT · MMXXVI · xero harrison · https://x-e.ro
