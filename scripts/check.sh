#!/bin/sh
# Static checks and tests, for CI and before a merge: the Rust builds, is
# formatted and clean under clippy, its unit tests pass, the black-box tests
# pass against the built CLIs (the Rex ones only where rex is installed),
# every unit's Lua loads in Rex and passes lua-language-server against the
# Rex API (never rex.ui through pcall), the shell scripts pass shellcheck,
# and every JSON file is valid.
#
# sh scripts/check.sh           the full check (what CI runs)
# sh scripts/check.sh --quick   for every commit: the same, without the three
#                               big test files (work/e2e, worktree/e2e,
#                               work/safety) and the speed test; run the full
#                               check before a merge
set -eu
cd "$(dirname "$0")/.."
quick=0
case "${1:-}" in
	--quick) quick=1 ;;
	"") ;;
	*) echo "usage: sh scripts/check.sh [--quick]" >&2; exit 2 ;;
esac
# The test files the quick check leaves out: 62% of the node time.
slow="work/test/e2e.test.mjs worktree/test/e2e.test.mjs work/test/safety.test.mjs work/test/speed.serial.test.mjs"
skipped() { if [ "$quick" = 1 ]; then case " $slow " in *" $1 "*) return 0 ;; esac; fi; return 1; }
fail=0
err() { echo "FAIL: $*" >&2; fail=1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cargo fmt --check || err "cargo fmt --check (run cargo fmt)"
cargo build --release --locked --quiet || err "cargo build --release"
# Once the release build is done, clippy, cargo test and the node test files
# run side by side (the node tests use only target/release). Each job keeps
# its output and exit status in $tmp; a failure shows the job's name and the
# lines that say why, after all of them have finished.
pids=""
job() { n=$1; shift; { "$@" >"$tmp/$n.out" 2>&1 && echo 0 || echo $?; } >"$tmp/$n.rc" & pids="$pids $!"; }
failed() { [ "$(cat "$tmp/$1.rc")" != 0 ]; }
job clippy cargo clippy --all-targets --locked --quiet -- -D warnings
job cargo-test cargo test --locked --quiet
# One node process per file. The files with a wall-clock limit
# (*.serial.test.mjs) run one at a time afterwards, with nothing else going.
for f in */test/*.test.mjs; do
	case $f in *.serial.test.mjs) continue ;; esac
	if skipped "$f"; then continue; fi
	job "$(echo "$f" | tr / _)" node --test "$f"
done
# shellcheck disable=SC2086 # a list of pids
wait $pids
if failed clippy; then err "cargo clippy"; cat "$tmp/clippy.out" >&2; fi
if failed cargo-test; then err "cargo test"; grep -E "FAILED|panicked|^error" "$tmp/cargo-test.out" | head -20 >&2; fi
for f in */test/*.test.mjs; do
	case $f in *.serial.test.mjs) continue ;; esac
	if skipped "$f"; then continue; fi
	n=$(echo "$f" | tr / _)
	if failed "$n"; then err "$f fails (node --test $f)"; grep -E "^not ok|^✖|Error" "$tmp/$n.out" | head -20 >&2; fi
done
for f in */test/*.serial.test.mjs; do
	if skipped "$f"; then continue; fi
	n=$(echo "$f" | tr / _)
	node --test "$f" >"$tmp/$n.out" 2>&1 || { err "$f fails (node --test $f)"; grep -E "^not ok|^✖|Error" "$tmp/$n.out" | head -20 >&2; }
done
# What ran: the node reporter's own totals, summed over the files.
cat "$tmp"/*.out | awk '/^ℹ tests /{t+=$3} /^ℹ pass /{p+=$3} /^ℹ skipped /{s+=$3} /^ℹ fail /{f+=$3} END{printf "node tests: %d run, %d passed, %d failed, %d skipped\n", t, p, f, s}'

for lua in */rex/*.lua; do
	case $lua in */paths.lua) continue ;; esac
	unit=${lua%%/*} name=$(basename "$lua" .lua)
	if command -v rex >/dev/null 2>&1; then
		printf 'return { wt = "/usr/bin/true", ql = "/usr/bin/true", rxo = "/usr/bin/true", root = "%s" }\n' "$PWD" > "$tmp/paths.lua"
		if [ "$name" = "$unit" ]; then
			printf 'package.path = "%s/?.lua;" .. package.path\nrequire("%s.rex.%s").setup{ paths = "%s/paths.lua" }\n' "$PWD" "$unit" "$name" "$tmp" > "$tmp/init.lua"
		else
			# A module or a script (rex do): it must compile.
			printf 'assert(loadfile("%s/%s"))\n' "$PWD" "$lua" > "$tmp/init.lua"
		fi
		rex config check "$tmp/init.lua" > "$tmp/check.out" 2>&1 || { err "$lua doesn't load in Rex"; cat "$tmp/check.out" >&2; }
	elif command -v luac >/dev/null 2>&1; then
		luac -p "$lua" || err "$lua doesn't parse"
	else
		echo "skip: no rex or luac to check $lua"
	fi
done

# The Lua against the Rex API (types/rex.lua, .luarc.json): unknown rex.*
# functions and fields, wrong argument names or types, undefined globals,
# nil fields of our JSON shapes, unused locals. Any warning fails. Skipped
# where lua-language-server isn't installed, except in CI.
if command -v lua-language-server >/dev/null 2>&1; then
	NO_COLOR=1 lua-language-server --check . --configpath=.luarc.json --checklevel=Warning --check_format=pretty \
		--logpath="$tmp/luals-log" --metapath="$tmp/luals-meta" > "$tmp/luals.out" 2>&1 ||
		{ err "lua-language-server found problems in the Lua"; tr '\r' '\n' < "$tmp/luals.out" | grep -vE '^ *(>|$|Initializing)' >&2; }
elif [ "${CI:-}" = true ]; then
	err "lua-language-server isn't installed (CI installs it; see .github/workflows/ci.yml)"
else
	echo "skip: no lua-language-server to check the Lua (brew install lua-language-server)"
fi
# A prompt can't be shown under pcall or xpcall: Rex returns nil, "failed"
# without asking anyone, so a confirm through pcall always says no. Call
# rex.ui.pick/input directly and check the reason it returns.
if grep -nE 'x?pcall\( *rex\.ui\.' -- */rex/*.lua >&2; then err "rex.ui called through pcall (Rex refuses to show a prompt there)"; fi

if command -v shellcheck >/dev/null 2>&1; then shellcheck install.sh scripts/*.sh || err "shellcheck"; else echo "skip: no shellcheck"; fi
for f in $(git ls-files '*.json'); do node -e 'JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"))' "$f" 2>/dev/null || err "$f isn't valid JSON"; done

if [ "$fail" = 0 ]; then
	if [ "$quick" = 1 ]; then echo "quick check passed (not run: $slow; run the full check before a merge)"; else echo "all checks passed"; fi
fi
exit "$fail"
