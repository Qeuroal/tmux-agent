#!/usr/bin/env bash
set -eu
cd -- "$(dirname -- "$0")"

fail() {
    local summary="tmux-agent: $1" message
    message=$(printf '%s\n\n%s\n\n%s' "$summary" "$2" 'Fix the issue and reload tmux.conf to retry.')
    # TPM discards stderr. Pass the message as data, never as shell code.
    printf '%s\n' "$message" >&2
    tmux display-popup -E -w 90% -h 80% -T ' tmux-agent ' -e "TMUX_AGENT_NOTICE=$message" \
        sh -c 'printf "%s\n\nPress Enter to close.\n" "$TMUX_AGENT_NOTICE"; read -r answer' ||
        tmux display-message -d 10000 -l "$summary"
    exit 1
}

install_hint() {
    if [[ $(uname -s) == Darwin ]]; then
        printf '%s\n' 'macOS: xcode-select --install (for make and the linker)' \
            'brew install rust  # Includes rustc and Cargo'
    elif command -v pacman >/dev/null; then
        printf '%s\n' 'Arch / Manjaro: rust provides the cargo target.' \
            'Cargo: sudo pacman -S --needed cargo' \
            'All build tools: sudo pacman -S --needed make gcc rust cargo'
    elif command -v apt >/dev/null; then
        printf '%s\n' 'Ubuntu / Debian: sudo apt install build-essential rustc cargo'
    elif command -v dnf >/dev/null; then
        printf '%s\n' 'Fedora: sudo dnf install make gcc rust cargo'
    else
        printf '%s\n' 'Use your system package manager to install make, a C linker, rustc and Cargo.'
    fi
}

check_build_tools() {
    local issues="" version minimum major minor fallback=""
    minimum=$(awk -F '"' '/^rust-version *=/ {print $2; exit}' Cargo.toml)
    [[ $minimum =~ ^[0-9]+\.[0-9]+$ ]] || fail 'Invalid rust-version in Cargo.toml' 'Check the plugin source tree.'
    IFS=. read -r major minor <<< "$minimum"
    command -v make >/dev/null || issues="make"
    cargo --version >/dev/null 2>&1 || issues="${issues:+$issues, }cargo"
    if ! version=$(rustc --version 2>/dev/null) || [[ ! $version =~ ^rustc[[:space:]]([0-9]+)\.([0-9]+)\. ]]; then
        issues="${issues:+$issues, }rustc"
    elif (( BASH_REMATCH[1] < major || (BASH_REMATCH[1] == major && BASH_REMATCH[2] < minor) )); then
        issues="${issues:+$issues, }$version (need >= $minimum)"
        fallback=$'\nIf the system package is too old, install rustup from https://rustup.rs/'
        fallback+=$'\nThen run: rustup toolchain install stable --component cargo'
    fi
    if [[ -n $issues ]]; then
        fail "Missing or outdated: $issues" "Required: make, Cargo and Rust >= $minimum.

$(install_hint)$fallback

Verify: rustc --version && cargo --version"
    fi
}

[[ -f Cargo.toml ]] || fail 'Missing Cargo.toml' 'Install the complete tmux-agent source tree.'
if [[ -x bin/tmux-agents ]]; then
    newer=$(find src Cargo.lock Cargo.toml Makefile -newer bin/tmux-agents -print -quit) ||
        fail 'Cannot check source files' 'Check the plugin source tree.'
    if [[ -z $newer ]]; then
        exec ./bin/tmux-agents plugin
    fi
fi

build_plugin() {
    if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
        export PATH="$PATH:$HOME/.cargo/bin"
    fi
    check_build_tools
    local log="$PWD/target/tmux-agent-build.log"
    mkdir -p target || fail 'Cannot create build directory' "$PWD/target"
    make build > "$log" 2>&1 || fail "Build failed. See $log" 'Check the build log and directory permissions.'
}

build_plugin
exec ./bin/tmux-agents plugin
