#!/usr/bin/env bash
set -eu

root=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)
if [[ ! -x "$root/bin/tmux-agents" ]]; then
  tmux display-message 'tmux_agents: missing bin/tmux-agents. Install a release or run make.'
  exit 1
fi

option() {
  local value
  value=$(tmux show-options -gqv "@agents-$1")
  printf '%s' "${value:-$2}"
}

width=$(option width 85%)
position=$(option position center)
theme=$(option theme catppuccin-macchiato)
preview=$(option preview on)
case $position in
  center) geometry="-h 70%" ;;
  left) geometry="-x 0 -y 0 -h 100%" ;;
  right) geometry="-x R -y 0 -h 100%" ;;
  *) tmux display-message 'Invalid @agents-position (center/left/right)'; exit 1 ;;
esac
if ! [[ $width =~ ^[1-9][0-9]*%?$ && $preview =~ ^(on|off)$ && $theme =~ ^(catppuccin-macchiato|default)$ ]]; then
  tmux display-message 'Invalid tmux_agents width, preview or theme'
  exit 1
fi

tmux set-environment -g TMUX_AGENTS_BIN "$root/bin/tmux-agents"
command='exec "$TMUX_AGENTS_BIN" #{q:client_name} #{pane_id}'
open=$(option key e)
if [[ $open != off ]]; then
  popup="tmux display-popup -c #{q:client_name} -E $geometry -w $width"
  tmux bind-key "$open" run-shell "$popup '$command open $theme $preview'"
fi
for entry in 'prev [' 'next ]'; do
  action=${entry% *}
  key=$(option "$action-key" "${entry#* }")
  if [[ $key != off ]]; then
    tmux bind-key -r "$key" run-shell "$command $action"
  fi
done
