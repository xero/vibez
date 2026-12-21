#!/usr/bin/env bash
# The playlist check of docs/ARCHITECTURE.md, Around the code. Run it by hand
# as `bash scripts/playlist_check.sh BINARY [MUSIC]`. BINARY is the vibez to
# test, and MUSIC is the music folder. A MUSIC that is left out is `~/Music`,
# and an empty one is refused. The script makes playlists of MUSIC with the
# vibez flags, and it compares what vibez prints and writes with lists it
# works out itself with find and sort. No expected value comes from vibez.
# Each comes from docs/ARCHITECTURE.md, Player boundary and Playlists, and one
# of them is a reading of it. The doc says a folder gives the audio files
# under it, and the script takes a folder with none to give an empty playlist
# and status 0. A folder that can't be read is left out of the lists, as the
# doc says a folder search leaves it out. The script only reads MUSIC, and its
# playlists go to a temp folder that a failing run keeps. MUSIC has to stay as
# it is while the script runs. It exits with 0 when every check passes, 1 when
# one fails, and 2 when it refuses to run or finds that MUSIC changed.
set -u

# The doc's order is byte order, and its extension match folds ASCII letters
# only, so every tool below works on bytes.
export LC_ALL=C

die() { echo "playlist_check: $1" >&2; exit 2; }

case $# in 1 | 2) ;; *) die "usage: bash scripts/playlist_check.sh BINARY [MUSIC]" ;; esac
bin=$1
# Only a MUSIC that is left out is the default. An empty one is most likely
# an unset variable, and the default would be a run on the wrong tree.
music=${2-${HOME:-}/Music}
[ -n "$music" ] || die "MUSIC is empty"
[ -f "$bin" ] && [ -x "$bin" ] || die "no program at $bin"
# The shell looks up a name with no slash on PATH.
case $bin in */*) ;; *) bin=./$bin ;; esac
[ -d "$music" ] || die "no folder at $music"
# The physical path is absolute and holds no link and no `..`, so vibez has
# nothing to make absolute and writes each path as find prints it.
music=$(CDPATH='' cd -- "$music" && pwd -P) || die "can't open $music"

# The system's mktemp ignores TMPDIR unless it gets a template.
t=${TMPDIR:-/tmp}
tmp=$(mktemp -d "${t%/}/playlist_check.XXXXXX") || die "can't make a temp folder"
fail=0 keep=
trap '[ -n "$keep" ] || rm -rf "$tmp"' EXIT
lists="$tmp/lists" conf="$tmp/settings.toml" w="$tmp/want"
mkdir "$tmp/home" "$w"

utf8() { iconv -f UTF-8 -t UTF-8 <"$1" >/dev/null 2>&1; }

# By the TOML specification, String, a literal string has no escape, so it
# can't hold a single quote, and it takes no control character but tab. A
# TOML file is UTF-8.
case ${tmp//$'\t'/} in
	*\'* | *[[:cntrl:]]*) die "the temp folder's path can't be a TOML literal string: $tmp" ;;
esac
printf "[library]\nplaylists = '%s'\n" "$lists" >"$conf"
utf8 "$conf" || die "the temp folder's path isn't UTF-8: $tmp"

# A folder search takes a regular file, or a link to one, whose extension is
# in the doc's list in any ASCII letter case. The `?` keeps out a name that
# is only a period and an extension, such as `.mp3`. Without -L, find follows
# no link to a folder.
take=()
for e in aac flac m4a m4b m4p m4r mp3 mp4 oga ogg wav wave; do
	take+=(-o -iname "?*.$e")
done
take=(\( "${take[@]:1}" \) \( -type f -o -type l -exec test -f {} \; \))

# What a folder search of $1 gives, in the doc's order. Paths compare one
# name at a time, and whole lines sort that way once the slash is the lowest
# byte a line holds.
want() { find "$1" "${take[@]}" -print | tr / '\001' | sort | tr '\001' /; }

# A folder search skips a subfolder it can't read, and find leaves the same
# folder out, so find's status decides nothing. find names each such folder
# on stderr here, and every later listing is silent.
want "$music" >"$w/all"
# A line break in a path would read as two entries, and a byte 0x01 would
# come back from `want` as a slash.
bad=$(find "$music" "${take[@]}" \
	\( -path $'*\n*' -o -path $'*\r*' -o -path $'*\001*' \) -print 2>/dev/null)
[ -z "$bad" ] || die "a path holds a line break, a carriage return, or a byte 0x01: $bad"
[ -s "$w/all" ] || die "no audio file under $music"
# No UTF-8 sequence spans a line break, so a list that isn't UTF-8 has a
# line that isn't.
utf8 "$w/all" || while IFS= read -r p; do
	printf '%s\n' "$p" >"$tmp/line"
	utf8 "$tmp/line" || die "a path isn't UTF-8: $p"
done <"$w/all"
count=$(grep -c '' "$w/all") files=files
[ "$count" -ne 1 ] || files=file
echo "music: $count $files under $music"

# vibez searches MUSIC again on every call, so the lists hold only while the
# tree stays as find first saw it. A tree that changed has no expected side,
# and a difference found on one is no fault of vibez.
moved() { die "$music changed during the run, so run it again once the folder is still"; }
still() {
	want "$music" >"$tmp/now" 2>/dev/null
	cmp -s "$w/all" "$tmp/now" || moved
}

# Runs vibez with a flag and its PATHs. The settings file pins the playlist
# folder, and the home and XDG folders keep a run that lost it off the real
# ones. Leaves the output in `out` and `err` and the status in `s`.
v() {
	HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/home/.config" XDG_DATA_HOME="$tmp/home/.local/share" \
		"$bin" --config="$conf" "$@" >"$tmp/out" 2>"$tmp/err" </dev/null
	s=$?
}

# A check gathers the reasons it failed, and `end` prints its line. The
# reasons are indented, so no line of a difference reads as a result line.
# A failure is reported only once MUSIC is seen to be still.
pass=0 why=
no() { why="$why$1"$'\n'; }
end() {
	if [ -z "$why" ]; then
		pass=$((pass + 1))
		echo "ok $1"
	else
		still
		fail=$((fail + 1))
		echo "FAIL $1"
		printf '%s' "$why" | sed 's/^/	/'
	fi
	why=
}

st() { [ "$s" -eq "$1" ] || no "status $s, want $1"; }
mute() { [ ! -s "$tmp/out" ] || no "stdout isn't empty: $(head -n 5 "$tmp/out")"; }
quiet() { st 0; mute; [ ! -s "$tmp/err" ] || no "stderr isn't empty: $(head -n 5 "$tmp/err")"; }

# $3 holds the bytes of $2, which is the expected side. $1 names $3.
same() {
	local d
	d=$(diff -r "$2" "$3" 2>&1 | head -n 5)
	[ -z "$d" ] || no "$1 differs, with < for the expected lines and > for vibez's:"$'\n'"$d"
}

# The playlist $1 is the list in the file $2, in its file and in `--show`.
holds() {
	same "$1.m3u8" "$2" "$lists/$1.m3u8"
	v --show="$1"; st 0; same "--show=$1" "$2" "$tmp/out"
}

: >"$w/none"
v --list; st 0; same "--list" "$w/none" "$tmp/out"; end list-empty

v --new=all "$music"; quiet; holds all "$w/all"; end new-all

# One playlist for each folder directly inside MUSIC, hidden ones too. A
# glob takes any name, and a link to a folder gets no playlist. Neither does
# a folder that can't be read, which is an error as a PATH of its own and is
# skipped only under one. A folder's name can hold a line break, which would
# print as a line of its own, so the label shows each control character as
# `?`.
n=0 names=all
for d in "$music"/* "$music"/.[!.]* "$music"/..?*; do
	[ -d "$d" ] && [ ! -L "$d" ] && [ -r "$d" ] || continue
	n=$((n + 1))
	name=$(printf 'dir-%03d' "$n")
	names="$names"$'\n'"$name"
	want "$d" >"$w/$name" 2>/dev/null
	v --new="$name" "$d"; quiet; same "$name.m3u8" "$w/$name" "$lists/$name.m3u8"; end "$name ${d//[[:cntrl:]]/?}"
done

v --new=mix "$music"; quiet; holds mix "$w/all"; end new-mix
cat "$w/all" "$w/all" >"$w/mix"
v --add=mix "$music"; quiet; holds mix "$w/mix"; end add-folder
first=$(head -n 1 "$w/all")
printf '%s\n' "$first" >>"$w/mix"
v --add=mix "$first"; quiet; holds mix "$w/mix"; end add-file

printf '%s\nmix\n' "$names" | sort >"$w/list"
v --list; st 0; same "--list" "$w/list" "$tmp/out"; end list

printf '%s\n' "$names" | sort >"$w/list"
v --delete=mix; quiet
v --list; st 0; same "--list" "$w/list" "$tmp/out"; end delete

# With `mix` gone, the folder holds `all` and each `dir-NNN` and no other
# file. This copy comes from find's lists, so a flag that wrote to a playlist
# it wasn't given shows here. Any flag above can be the one, so the check has
# a label of its own.
mkdir "$w/folder"
for name in $names; do cp "$w/$name" "$w/folder/$name.m3u8"; done
same "the playlist folder" "$w/folder" "$lists"; end playlist-folder

# An error that is no usage error exits with status 1, prints nothing on
# stdout and `vibez:` with the reason on stderr, and changes no file.
refused() {
	st 1; mute
	grep -q '^vibez:.' "$tmp/err" || no "stderr has no line of vibez: and a reason"
	same "the playlist folder" "$w/folder" "$lists"
}
# Two PATHs, so a list made again differs from `all` even when MUSIC holds
# one file.
v --new=all "$first" "$first"; refused; end new-exists
v --new=.hid "$first"; refused; end new-period
# A name no playlist has is such an error too. `--add` gets a PATH, so the
# missing playlist is the call's only fault.
v --show=nope; refused; end show-missing
v --add=nope "$first"; refused; end add-missing
v --delete=nope; refused; end delete-missing

# The doc gives a usage error its status and an empty stdout, and no more.
# `all` exists, so the missing PATH is the call's only fault.
v --add=all; st 2; mute; end add-no-path
v --list "$music"; st 2; mute; end list-path

still
echo "result: $pass passed, $fail failed"
[ "$fail" -eq 0 ] || { keep=1; echo "kept $tmp"; exit 1; }
