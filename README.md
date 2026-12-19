# vibez

> [!NOTE]
> A terminal mp3 player written in Rust for macOS, Linux, and Windows. This page says what vibez is, how to start it, and how it is licensed.

---

## What it is

vibez plays mp3s in a terminal. It splits the screen into panes the way tmux does, and you drive it with modes the way you drive vim. Each pane shows one of five screens: now playing, track metadata, playlist browser, visualizer, and album art. Any pane can show any screen.

vibez is built in slices, and only the first one exists. The panes, the modes, the mode alert, the border animation, and the settings file all work. The five screens are placeholders that show their names, and nothing plays yet.

The design and the order of the slices are in [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md).

---

## Getting started

You need Rust 1.89 or newer. Cargo fetches everything else.

```sh
cargo run
```

Every command starts with the leader, `ctrl-w`. Press it, then one of these keys:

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

A mode holds until you press `Esc`. Inside a mode, `h`, `j`, `k`, and `l` or the arrow keys pick the direction. `ctrl-c` quits from anywhere.

Settings are optional. On macOS and Linux vibez reads `$XDG_CONFIG_HOME/vibez/settings.toml`, or `~/.config/vibez/settings.toml` when that variable isn't set. On Windows it reads `%APPDATA%\vibez\settings.toml`. Pass `--config=FILE` to read another file, and run `vibez --help` for the other options.

---

## License

Licensed MIT · MMXXVI · xero harrison · https://x-e.ro
