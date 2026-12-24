#!/usr/bin/env bash
# Checks the Yazi wrappers that install.sh writes to shell startup files, in
# bash and, when installed, zsh and fish. Uses a scratch home and a fake yazi.
set -euo pipefail

installer="$(cd "$(dirname "$0")" && pwd)/install.sh"
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
mkdir -p "$home/bin" "$home/.config/fish"
touch "$home/.bashrc" "$home/.zshrc"
# shellcheck disable=SC2016
printf '#!/bin/sh\necho "$TERM_PROGRAM:$1"\n' >"$home/bin/yazi"
chmod +x "$home/bin/yazi"

env -i HOME="$home" PATH="$home/bin:$PATH" SHELL=/bin/bash \
	sh "$installer" --only yazi --skip yazi-theme --yes >/dev/null

failed=0
# check <shell> <expected> <code> [VAR=value...]
check() {
	local shell=$1 expected=$2 code=$3 actual
	shift 3
	local run=("$shell" -c)
	case $shell in
	bash) run=(bash --rcfile "$home/.bashrc" -ic) ;;
	zsh) run=(zsh -ic) ;;
	esac
	actual=$(env -i HOME="$home" PATH="$home/bin:$PATH" "$@" \
		timeout -s KILL 10 "${run[@]}" "$code" 2>/dev/null </dev/null || true)
	if [[ $actual != "$expected" ]]; then
		printf 'FAIL %s [%s] %s: expected %q, got %q\n' "$shell" "$*" "$code" "$expected" "$actual"
		failed=1
	fi
}

for shell in bash zsh fish; do
	command -v "$shell" >/dev/null || { echo "skip $shell"; continue; }
	for cmd in yazi y; do
		check "$shell" "ghostty:a b" "$cmd 'a b'" NGMUX=x TERM_PROGRAM=nxgterm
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
printf 'function yazi() { y "$@"; }\n%s\n' "$rc" >"$home/.bashrc"
check bash "ghostty:a" "yazi a" NGMUX=x TERM_PROGRAM=nxgterm
check bash "nxgterm:a" "yazi a" TERM_PROGRAM=nxgterm

exit "$failed"
