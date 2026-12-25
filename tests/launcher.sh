#!/usr/bin/env bash
# Run the real TPM entry in a disposable tree with no system toolchain or tmux.
set -euo pipefail
lab=$(mktemp -d)
trap 'rm -rf -- "$lab"' EXIT
mkdir -p "$lab/tools" "$lab/plugin dir/src" "$lab/home/.cargo/bin"
cp agents.tmux Cargo.toml Cargo.lock Makefile "$lab/plugin dir/"
for tool in dirname awk find mkdir; do
    ln -s "$(command -v "$tool")" "$lab/tools/$tool"
done
cd "$lab/plugin dir"

stub() {
    printf '%s\n' '#!/bin/sh' "$2" > "$1"
    chmod +x "$1"
}

launch() {
    HOME="$lab/home" PATH="$lab/tools:$lab/${manager:-unknown}" "$BASH" ./agents.tmux >output 2>&1
}

expect_failure() {
    : > notices
    if launch; then
        echo "Expected launcher failure: $1" >&2
        exit 1
    fi
    grep -F "$1" notices >/dev/null || { cat output notices >&2; exit 1; }
}

stub "$lab/tools/tmux" 'echo "$*" >> notices'
stub "$lab/tools/uname" 'echo Linux'
expect_failure 'Missing or outdated: make, cargo, rustc'
grep -F 'display-popup' notices >/dev/null
grep -F 'system package manager' notices >/dev/null

for manager in pacman apt dnf; do
    mkdir "$lab/$manager"
    stub "$lab/$manager/$manager" 'echo unexpected > invoked; exit 1'
    expect_failure "sudo $manager "
    grep -F 'cargo --version' notices >/dev/null
    case "$manager" in
        pacman)
            grep -F 'sudo pacman -S --needed cargo' notices >/dev/null
            grep -F 'sudo pacman -S --needed make gcc rust cargo' notices >/dev/null
            ;;
        apt) grep -F 'build-essential rustc cargo' notices >/dev/null ;;
        dnf) grep -F 'make gcc rust cargo' notices >/dev/null ;;
    esac
    if grep -Fq 'rustup.rs' notices; then exit 1; fi
done
test ! -e invoked
unset manager
stub "$lab/tools/uname" 'echo Darwin'
expect_failure 'brew install rust'
grep -F 'Includes rustc and Cargo' notices >/dev/null
stub "$lab/tools/uname" 'echo Linux'

stub "$lab/tools/make" 'echo "simulated build failure" >&2; exit 2'
stub "$lab/home/.cargo/bin/cargo" 'echo "cargo 1.85.0"'
stub "$lab/home/.cargo/bin/rustc" 'echo "rustc 1.84.1"'
stub "$lab/tools/tmux" 'test "$1" = display-message || exit 1; echo "$*" >> notices'
expect_failure 'rustc 1.84.1 (need >= 1.85)'
grep -F 'https://rustup.rs/' output >/dev/null
grep -F 'rustup toolchain install stable --component cargo' output >/dev/null
test ! -e target/tmux-agent-build.log

stub "$lab/home/.cargo/bin/rustc" 'echo "rustc 1.85.0"'
expect_failure 'Build failed'
grep -F 'target/tmux-agent-build.log' notices >/dev/null
grep -F 'simulated build failure' target/tmux-agent-build.log >/dev/null

mkdir bin
stub "$lab/tools/make" 'test "$1" = build && /bin/cp ./fixture bin/tmux-agents'
stub fixture 'test "$1" = plugin && echo loaded'
launch
grep -Fx loaded output >/dev/null

# A fresh binary needs no toolchain. A stale binary must not run on failure.
stub "$lab/home/.cargo/bin/rustc" 'exit 1'
launch
grep -Fx loaded output >/dev/null
touch -t 200001010000 bin/tmux-agents
expect_failure 'Missing or outdated: rustc'

# Keep PATH tools ahead of the fallback, even when only one tool is missing.
stub "$lab/tools/rustc" 'echo "rustc 1.90.0"'
stub "$lab/tools/make" 'rustc --version; cargo --version; exit 2'
expect_failure 'Build failed'
grep -Fx 'rustc 1.90.0' target/tmux-agent-build.log >/dev/null
grep -Fx 'cargo 1.85.0' target/tmux-agent-build.log >/dev/null
stub "$lab/tools/cargo" 'echo "cargo 1.90.0"'
expect_failure 'Build failed'
grep -Fx 'cargo 1.90.0' target/tmux-agent-build.log >/dev/null
echo 'TPM launcher checks passed'
