#!/usr/bin/env bash
# The import fences of docs/ARCHITECTURE.md, Import fences. Run it from the
# repo root with no arguments. It reads only .rs files and cuts every `//`
# comment first, so a comment may name a fenced crate. A grep can't tell a
# terminal handle from a widget, so the fences on app are checked by reading.
set -u

fail() { echo "import fence broken: $1"; exit 1; }

# A string literal that ends on its own line. A `//` inside one starts no
# comment, so the code before a comment is a run of strings, of `"` as a
# character literal, and of anything else that holds no `"` and no `//`.
str='"([^"\\]|\\.)*"'
before="([^\"/]|$str|/[^\"/]|/$str|'\\\\?\"')*"

# A `use` list wrapped over several lines becomes one line in the form of a
# short list, so each check below reads the whole import. A list is joined
# only inside its own file.
join='
	{ file = $0; sub(/:.*/, "", file) }
	held != "" && file == from {
		sub(/^[^:]*:[0-9]*:[ \t]*/, "")
		held = held " " $0
		if (!/;/) next
		gsub(/\{ /, "{", held)
		gsub(/,? \}/, "}", held)
		print held
		held = ""
		next
	}
	held != "" { print held; held = "" }
	/^[^:]*:[0-9]*:[ \t]*(pub(\([^)]*\))? +)?use[ \t]/ && !/;/ { held = $0; from = file; next }
	{ print }
	END { if (held != "") print held }
'

# Every line under src as file:line:code.
code=$(grep -rn --include='*.rs' '' src | sed -E "s#^($before)//.*#\\1#" | awk "$join")

# The lines of code that match an extended regular expression.
hits() { printf '%s\n' "$code" | grep -E "$1"; }

# A character that can't be part of a name. A crate's name counts only as a
# whole name, however it is imported: in a path, alone, renamed, or in braces.
W='[^A-Za-z0-9_]'

hits '^src/shell/.*hypertile' >/dev/null || fail "shell holds no hypertile wrapper"
if hits 'hypertile' | grep -v '^src/shell/'; then
	fail "hypertile outside shell"
fi

hits '^src/player/.*rodio' >/dev/null || fail "player holds no audio crate"
if hits 'rodio|cpal|symphonia' | grep -v '^src/player/'; then
	fail "an audio crate outside player"
fi

hits '^src/model/.*lofty' >/dev/null || fail "model holds no tag crate"
if hits 'lofty' | grep -v '^src/model/'; then
	fail "lofty outside model"
fi

if hits 'signal_hook' | grep -v '^src/term\.rs:'; then
	fail "signal-hook outside term.rs"
fi

hits '^src/art/.*zune_jpeg' >/dev/null || fail "art holds no JPEG decoder"
if hits 'zune_jpeg|zune_core' | grep -v '^src/art/'; then
	fail "the JPEG decoder outside art"
fi

# `png` is also a word in a MIME type such as "image/png", so only an import
# of the crate counts: a path that starts with its name, or its name in a
# `use` item or an `extern crate` item.
item="^[^:]*:[0-9]*:[[:space:]]*(pub(\\([^)]*\\))? +)?(use|extern +crate)[[:space:]]"
png="(^|$W)png::|$item(.*$W)?png($W|\$)"
hits "^src/art/.*$W(png)::" >/dev/null || fail "art holds no PNG decoder"
if hits "$png" | grep -v '^src/art/'; then
	fail "the PNG decoder outside art"
fi

hits '^src/synesthesia/.*rustfft' >/dev/null || fail "synesthesia holds no FFT crate"
if hits 'rustfft' | grep -v '^src/synesthesia/'; then
	fail "rustfft outside synesthesia"
fi

# A path that starts at one of the four modules, and a `crate::` import that
# names one anywhere on its line.
fenced='(app|shell|screens|config)'
if hits "^src/player/.*($W$fenced::|crate::(.*$W)?$fenced($W|\$))"; then
	fail "player imports a UI module or config"
fi

if hits "$W(ratatui|crossterm)($W|\$)" | grep -E '^src/((art|cli|model|player|synesthesia)/|(main|lib)\.rs:)'; then
	fail "ratatui or crossterm in art, cli, model, player, synesthesia, main.rs, or lib.rs"
fi

# config may write `ratatui::style::Color` and a `Key` type under
# `crossterm::event`, alone or in one pair of braces. Each sed cuts the paths
# that are allowed and prints the lines that still name the crate.
if hits '^src/config/' |
	sed -nE "h; s/ratatui::style::Color($W|\$)/\\1/g; /${W}ratatui($W|\$)/{x;p;}" |
	grep .; then
	fail "config uses more of ratatui than its color type"
fi
if hits '^src/config/' |
	sed -nE "h; s/crossterm::event::(Key[A-Za-z]*|\\{Key[A-Za-z]*(, Key[A-Za-z]*)*\\})($W|\$)/\\3/g; /${W}crossterm($W|\$)/{x;p;}" |
	grep .; then
	fail "config uses more of crossterm than its key types"
fi
