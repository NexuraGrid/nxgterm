#!/usr/bin/env bash
# Checks the Yazi wrappers that install.sh writes to shell startup files, in
# bash and, when installed, zsh and fish. Uses a scratch home and a fake yazi.
# Shells named in REQUIRE_SHELLS must be installed.
set -euo pipefail

installer="$(cd "$(dirname "$0")" && pwd)/install.sh"
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
mkdir -p "$home/bin" "$home/.config/fish"
touch "$home/.bashrc" "$home/.zshrc"
# shellcheck disable=SC2016
printf '#!/bin/sh\necho "$TERM_PROGRAM:$1"\n' >"$home/bin/yazi"
# shellcheck disable=SC2016
# Stands in for the look at the size in pixels, which needs a terminal.
printf '#!/bin/sh\nexit "${NO_PIXELS:-0}"\n' >"$home/bin/perl"
chmod +x "$home/bin/yazi" "$home/bin/perl"
perl=$(command -v perl)

env -i HOME="$home" PATH="$home/bin:$PATH" SHELL=/bin/bash \
	sh "$installer" --only yazi --skip yazi-theme --yes >/dev/null

failed=0
# check <shell> <expected> <code> [VAR=value...]
check() {
	local shell=$1 expected=$2 code=$3 actual status=0
	shift 3
	local run=("$shell" -c)
	case $shell in
	bash) run=(bash --rcfile "$home/.bashrc" -ic) ;;
	zsh) run=(zsh -ic) ;;
	esac
	# shellcheck disable=SC2016
	# A shell stuck in a loop is killed after 10 seconds; macOS has no timeout(1).
	actual=$(env -i HOME="$home" PATH="$home/bin:$PATH" "$@" \
		"$perl" -e 'alarm 10; exec @ARGV or die "$ARGV[0]: $!"' "${run[@]}" "$code" \
		2>"$home/stderr" </dev/null) || status=$?
	if [[ $actual != "$expected" ]]; then
		printf 'FAIL %s [%s] %s: expected %q, got %q\n' "$shell" "$*" "$code" "$expected" "$actual"
		printf '  exit status %s; stderr:\n' "$status"
		sed 's/^/    /' "$home/stderr" | head -n 20
		failed=1
	fi
}

for shell in bash zsh fish; do
	if ! command -v "$shell" >/dev/null; then
		echo "skip $shell"
		[[ " ${REQUIRE_SHELLS:-} " != *" $shell "* ]] || { echo "FAIL $shell is required"; failed=1; }
		continue
	fi
	for cmd in yazi y; do
		check "$shell" "ghostty:a b" "$cmd 'a b'" NGMUX=x TERM_PROGRAM=nxgterm
		check "$shell" "nxgterm:a b" "$cmd 'a b'" NGMUX=x TERM_PROGRAM=nxgterm NO_PIXELS=1
		check "$shell" "WezTerm:a b" "$cmd 'a b'" NGMUX=x TERM_PROGRAM=WezTerm
		check "$shell" "nxgterm:a b" "$cmd 'a b'" TERM_PROGRAM=nxgterm
	done
	# The shell keeps its own value.
	# shellcheck disable=SC2016
	check "$shell" $'ghostty:a\nnxgterm' 'yazi a; echo $TERM_PROGRAM' NGMUX=x TERM_PROGRAM=nxgterm
	echo "checked $shell"
done

# A `yazi` of the user is kept, and `y` never runs it: it may call `y`.
rc=$(cat "$home/.bashrc")
printf 'function yazi() { echo mine; y "$@"; }\n%s\n' "$rc" >"$home/.bashrc"
check bash $'mine\nghostty:a' "yazi a" NGMUX=x TERM_PROGRAM=nxgterm
check bash $'mine\nnxgterm:a' "yazi a" TERM_PROGRAM=nxgterm

exit "$failed"
