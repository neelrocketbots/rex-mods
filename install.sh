#!/bin/sh
# Installs units of this repo for Rex.
#
#   sh install.sh               every unit
#   sh install.sh worktree      only those units
#   sh install.sh --uninstall   take them out again (init.lua lines, links, paths.lua)
#   sh install.sh --no-reload   don't ask the Rex server to reload its config
#
# First the CLIs are built: cargo build --release (Rust), into target/release
# ($REX_MODS_TARGET: binaries built already, no build).
# For each unit (a folder with src/main.rs or rex/):
#   its CLI      (the [[bin]] in Cargo.toml whose path is <unit>/src/main.rs)
#                linked into ~/.local/bin ($REX_MODS_BIN)
#   rex/<unit>.lua  required from ~/.config/rex/init.lua ($REX_CONFIG): a
#                package.path line, a require line and rex/init.lines (key
#                bindings), each added once and tagged "-- rex-mods:<unit>"
#                so --uninstall can take them out; the file is backed up to
#                init.lua.bak-<time> before a change, and put back if
#                rex config check then fails;
#                rex/paths.lua (gitignored) gets the absolute paths of the
#                unit's CLI and rex, so the Lua never relies on the server's PATH
#   rex/labels.lua  (quick-links) run by a LaunchAgent, com.rex-mods.labels
#                ($REX_MODS_AGENTS, default ~/Library/LaunchAgents), logging to
#                ~/Library/Logs/rex-mods ($REX_MODS_LOGS); it never starts a
#                Rex server (rex --autostart=false; launchd retries every 30 s)
#   work         ⌘E (rex/init.lines), and ⌘W guarded for 14 days: a cmd+w
#                line with a fixed date (install day + 14) kept across
#                re-installs; once it's past, the next install drops it and
#                ⌘W is Rex's Close again. Installing it also drops the keys
#                older versions bound (cmd+w, ctrl+cmd+w, cmd+l, cmd+r,
#                shift+cmd+r), so Rex's own come back. Dates are local
#                ($REX_MODS_TODAY: a fixed today, for tests).
# --uninstall checks the config it would leave first; if that fails it
# changes nothing.
# shared/ is code the units use, not a unit.
# A file that's already there and isn't this repo's link is left alone and
# reported. Running it again changes nothing. Then rex config check, and
# rex config reload when that passes.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
bindir=${REX_MODS_BIN:-$HOME/.local/bin}
init=${REX_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/rex/init.lua}
target=${REX_MODS_TARGET:-$here/target/release}
rex=$(command -v rex || true)

reload=yes uninstall=no units=""
for arg in "$@"; do
	case $arg in
		--no-reload) reload=no ;;
		--uninstall) uninstall=yes ;;
		-*) echo "unknown option $arg" >&2; exit 1 ;;
		shared) echo "shared isn't a unit" >&2; exit 1 ;;
		*) [ -f "$here/$arg/src/main.rs" ] || [ -d "$here/$arg/rex" ] || { echo "no unit named $arg" >&2; exit 1; }
		   units="$units $arg" ;;
	esac
done
if [ -z "$units" ]; then
	for dir in "$here"/*/; do
		u=$(basename "$dir")
		[ "$u" = shared ] && continue
		{ [ -f "$dir/src/main.rs" ] || [ -d "$dir/rex" ]; } && units="$units $u"
	done
fi

# The CLI a unit builds: the name of the [[bin]] whose path is <unit>/src/main.rs.
bin_of() {
	awk -v p="\"$1/src/main.rs\"" '/^\[/ { n = "" } /^name *=/ { n = $3 } /^path *=/ && $3 == p { gsub(/"/, "", n); print n }' "$here/Cargo.toml"
}

# ours LINK: a link into this repo or to the built CLIs.
ours() { case $(readlink "$1") in "$here"/*|"$target"/*) return 0 ;; esac; return 1; }

# link SOURCE TARGET: a symlink, replacing only an older link of ours.
link() {
	if [ -L "$2" ]; then
		ours "$2" && { ln -sfn "$1" "$2"; return; }
		echo "  left alone: $2 (a link to $(readlink "$2"))"
	elif [ -e "$2" ]; then
		echo "  left alone: $2 (already there)"
	else
		ln -s "$1" "$2"
	fi
}

agents=${REX_MODS_AGENTS:-$HOME/Library/LaunchAgents}
logs=${REX_MODS_LOGS:-$HOME/Library/Logs/rex-mods}
LABEL=com.rex-mods.labels

lctl() { [ "${REX_MODS_NO_LAUNCHCTL:-}" = 1 ] || launchctl "$@"; } # not in tests

# The label updater's LaunchAgent: written and loaded (left as it is when
# nothing changed and it's loaded), or with "off" unloaded and removed.
labels_agent() {
	plist="$agents/$LABEL.plist"
	if [ "$1" = off ]; then
		[ -f "$plist" ] && { lctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true; rm -f "$plist"; echo "Stopped the tab label updater ($LABEL)."; }
		return 0
	fi
	[ -n "$rex" ] || { echo "rex isn't on PATH: no tab label updater"; return 0; }
	mkdir -p "$agents" "$logs"
	cat > "$plist.new" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key><string>$LABEL</string>
	<key>ProgramArguments</key>
	<array>
		<string>$rex</string>
		<string>--autostart=false</string>
		<string>do</string>
		<string>$2/rex/labels.lua</string>
		<string>--all</string>
		<string>paths=$2/rex/paths.lua</string>
	</array>
	<key>EnvironmentVariables</key>
	<dict><key>PATH</key><string>$bindir:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string></dict>
	<key>RunAtLoad</key><true/>
	<key>KeepAlive</key><true/>
	<key>ThrottleInterval</key><integer>30</integer>
	<key>ProcessType</key><string>Background</string>
	<key>StandardOutPath</key><string>$logs/labels.log</string>
	<key>StandardErrorPath</key><string>$logs/labels.log</string>
</dict>
</plist>
EOF
	if cmp -s "$plist.new" "$plist" && { [ "${REX_MODS_NO_LAUNCHCTL:-}" = 1 ] || launchctl print "gui/$(id -u)/$LABEL" >/dev/null 2>&1; }; then
		rm -f "$plist.new"; return 0
	fi
	lctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
	mv "$plist.new" "$plist"
	# bootout can take a moment to let go of the label.
	for _ in 1 2 3 4 5; do
		lctl bootstrap "gui/$(id -u)" "$plist" 2>/dev/null && { echo "Started the tab label updater ($LABEL)."; return 0; }
		sleep 1
	done
	echo "Couldn't start $LABEL: launchctl bootstrap gui/$(id -u) $plist" >&2
}

lua_string() { printf '"%s"' "$(printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g')"; }

backed_up=no backup=""
backup_init() {
	[ "$backed_up" = yes ] && return
	backed_up=yes
	[ -s "$init" ] || return 0
	backup="$init.bak-$(date +%Y%m%d%H%M%S)"
	cp "$init" "$backup"
	prune_backups
}
# Keeps the 5 newest init.lua.bak-YYYYMMDDHHMMSS (the name this script gives
# them); a file named any other way is not ours and is left alone.
prune_backups() {
	# The glob sorts by name, and the names are timestamps: oldest first.
	n=0
	for f in "$init".bak-*; do
		[ -e "$f" ] || continue
		case "$f" in *.bak-[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]) n=$((n + 1)) ;; esac
	done
	for f in "$init".bak-*; do
		[ "$n" -gt 5 ] || break
		case "$f" in *.bak-[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]) rm -f -- "$f"; n=$((n - 1)) ;; esac
	done
}
# add_line UNIT LINE: LINE tagged for UNIT, once.
add_line() {
	tagged="$2 -- rex-mods:$1"
	grep -qxF -- "$tagged" "$init" 2>/dev/null && return
	backup_init
	printf '%s\n' "$tagged" >> "$init"
}

# The keys older versions bound: every rex-mods line binding one goes.
LEGACY='^rex\.bind\("(cmd\+w|ctrl\+cmd\+w|cmd\+l|cmd\+r|shift\+cmd\+r)", "(worktree_open|client\.close|links_open|open_file|session\.refresh)"\) -- rex-mods:'
drop_legacy() {
	[ -f "$init" ] && grep -qE "$LEGACY" "$init" || return 0
	backup_init
	grep -vE "$LEGACY" "$init" > "$init.tmp" || true
	mv "$init.tmp" "$init"
}

# Today, local (YYYY-MM-DD).
today=${REX_MODS_TODAY:-$(date +%Y-%m-%d)}
# The ⌘W guard's last day: the one init.lua has (an earlier install's),
# else today + 14 days.
guard_until() {
	old=$(sed -n 's/.*"close_guard", { \["until"\] = "\([0-9-]*\)" }.*-- rex-mods:work$/\1/p; s/^-- ⌘W guard ended \([0-9-]*\) -- rex-mods:work$/\1/p' "$init" 2>/dev/null | head -n1)
	if [ -n "$old" ]; then echo "$old"; return; fi
	date -j -v+14d -f %Y-%m-%d "$today" +%Y-%m-%d 2>/dev/null || date -d "$today +14 days" +%Y-%m-%d
}
# YYYYMMDD of a YYYY-MM-DD, to compare as numbers.
day_num() { printf '%s' "$1" | tr -d -; }

# rex config check, putting init.lua back as it was when that fails.
check_config() {
	[ -n "$rex" ] || { echo "rex isn't on PATH: run rex config reload once Rex is installed."; return; }
	if ! "$rex" config check "$init" > /dev/null 2>&1; then
		if [ -n "$backup" ]; then cp "$backup" "$init"; elif [ "$backed_up" = yes ]; then : > "$init"; fi
		echo "rex config check failed with the new lines, so $init was put back as it was. See: $rex config check $init" >&2
		exit 1
	fi
	echo "rex config check: ok"
	if [ "$reload" = yes ]; then "$rex" config reload && echo "Rex reloaded its config."; fi
}

if [ "$uninstall" = yes ]; then
	# The config without these units' lines, checked before anything goes.
	if [ -f "$init" ]; then
		cp "$init" "$init.candidate"
		for unit in $units; do
			grep -v -- " -- rex-mods:$unit\$" "$init.candidate" > "$init.tmp" || true
			mv "$init.tmp" "$init.candidate"
		done
		if cmp -s "$init" "$init.candidate"; then
			rm -f "$init.candidate"
		else
			if [ -n "$rex" ] && ! "$rex" config check "$init.candidate" > /dev/null 2>&1; then
				rm -f "$init.candidate"
				echo "Without these units' lines $init would fail rex config check (a line of yours may need one), so nothing was changed. See what's left that uses them, then run this again." >&2
				exit 1
			fi
			backup_init
			mv "$init.candidate" "$init"
		fi
	fi
	for unit in $units; do
		src="$here/$unit"
		for l in "$bindir"/*; do
			[ -L "$l" ] || continue
			case $(readlink "$l") in "$src"/*|"$src") rm "$l" ;; esac
		done
		b=$(bin_of "$unit")
		[ -n "$b" ] && [ -L "$bindir/$b" ] && [ "$(readlink "$bindir/$b")" = "$target/$b" ] && rm "$bindir/$b"
		[ -f "$src/rex/labels.lua" ] && labels_agent off
		rm -f "$src/rex/paths.lua"
		echo "uninstalled $unit"
	done
	[ -n "$backup" ] && echo "Backed up $init first ($backup)."
	check_config
	exit 0
fi

# Build the CLIs (all at once: they share their code), unless given built.
if [ -z "${REX_MODS_TARGET:-}" ]; then
	command -v cargo >/dev/null 2>&1 || { echo "cargo isn't on PATH: install Rust (https://rustup.rs), then run install.sh again" >&2; exit 1; }
	echo "Building the CLIs (cargo build --release)…"
	cargo build --release --locked --quiet --manifest-path "$here/Cargo.toml" || { echo "cargo build failed" >&2; exit 1; }
fi

for unit in $units; do
	src="$here/$unit"
	b=$(bin_of "$unit")
	if [ -n "$b" ] && [ ! -x "$target/$b" ]; then echo "$target/$b is missing (cargo build --release)" >&2; exit 1; fi
	# The guard's date, read before this unit's old lines go.
	[ "$unit" = work ] && until=$(guard_until)
	# Re-install: take this unit's old lines out first, so changed lines replace
	# them instead of piling up (add_line adds them back in order).
	if [ -f "$init" ] && grep -q -- " -- rex-mods:$unit\$" "$init"; then
		backup_init
		grep -v -- " -- rex-mods:$unit\$" "$init" > "$init.tmp" || true
		mv "$init.tmp" "$init"
	fi
	if [ -n "$b" ]; then
		mkdir -p "$bindir"
		link "$target/$b" "$bindir/$b"
	fi
	if [ -d "$src/rex" ]; then
		{
			echo "-- Written by install.sh: absolute paths, so the Lua never relies on the Rex server's PATH."
			echo "return {"
			echo "  root = $(lua_string "$here"),"
			[ -n "$b" ] && echo "  [$(lua_string "$b")] = $(lua_string "$target/$b"),"
			[ -n "$rex" ] && echo "  rex = $(lua_string "$rex"),"
			echo "  path = $(lua_string "$bindir:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"),"
			echo "}"
		} > "$src/rex/paths.lua"
		mkdir -p "$(dirname "$init")"
		[ -f "$init" ] || : > "$init"
		[ -s "$init" ] && [ "$(tail -c1 "$init" | od -An -c | tr -d ' ')" != '\n' ] && printf '\n' >> "$init"
		add_line "$unit" "-- added by $here/install.sh (sh install.sh --uninstall $unit takes these out)"
		add_line "$unit" "package.path = $(lua_string "$here/?.lua;") .. package.path"
		[ -f "$src/rex/$unit.lua" ] && add_line "$unit" "require(\"$unit.rex.$unit\").setup{ paths = \"$src/rex/paths.lua\" }"
		if [ -f "$src/rex/init.lines" ]; then
			while IFS= read -r line; do [ -n "$line" ] && add_line "$unit" "$line"; done < "$src/rex/init.lines"
		fi
		if [ "$unit" = work ]; then
			drop_legacy
			if [ "$(day_num "$today")" -lt "$(day_num "$until")" ]; then
				add_line work "rex.bind(\"cmd+w\", \"close_guard\", { [\"until\"] = \"$until\" })"
			else
				add_line work "-- ⌘W guard ended $until"
			fi
		fi
	fi
	[ -f "$src/rex/labels.lua" ] && labels_agent on "$src"
	echo "installed $unit"
done
[ -n "$backup" ] && echo "Backed up $init first ($backup)."

case ":$PATH:" in *":$bindir:"*) ;; *) echo "Note: $bindir isn't on your PATH; add it to use wt from a shell." ;; esac

check_config
