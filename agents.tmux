#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)
bin="$root/bin/tmux-agents"

need_build=0
if [[ ! -x "$bin" ]]; then
  need_build=1
elif [[ -n "$(find "$root" -maxdepth 1 \
  \( -name '*.go' -o -name 'go.mod' -o -name 'go.sum' -o -name 'Makefile' \) \
  -newer "$bin" -print 2>/dev/null | head -n 1)" ]]; then
  need_build=1
fi

if (( need_build )); then
  if command -v go >/dev/null 2>&1 && command -v make >/dev/null 2>&1; then
    if ! make -C "$root" >/dev/null 2>&1; then
      tmux display-message 'tmux_agents: build failed; run make manually.'
      [[ -x "$bin" ]] || exit 1
    fi
  else
    tmux display-message 'tmux_agents: missing bin/tmux-agents and Go; install Go or build manually.'
    [[ -x "$bin" ]] || exit 1
  fi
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
    tmux bind-key "$key" run-shell "$command $action"
  fi
done

# Keep the existing scroll action and sample only the pane receiving the event.
# Limit long wheel bursts to one background check per pane per second.
agent='#{m/r:^(codex|claude)$,#{pane_current_command}}'
mark_viewed="run-shell -b '$command scroll #{q:pane_current_command}'"
ready='#{!=:#{@tmux-agents-scroll},#{T:#{l:%s}}}'
scroll_check="if-shell -F '#{&&:$agent,$ready}'"
scroll_check+=' { set-option -pF @tmux-agents-scroll "#{T:#{l:%s}}" ;'
scroll_check+=" $mark_viewed }"

# In vi mode a single character has a selection start but selection_present is 0.
selected='#{||:#{selection_present},#{&&:#{==:#{mode-keys},vi},#{!=:#{selection_start_x},}}}'
# Match the final selection copy, including the last command in a mouse if-shell branch.
copy_pattern='(^|; )(send-keys -R?X copy-(selection|pipe)(-and-cancel|-no-clear)?( "[^"]*"| [^ ;"{}]+)?)( })?$'

view_bindings() {
  local line table key action copy check down=false ctrl_o_bound=false
  while IFS= read -r line; do
    read -r table key action <<< "${line#*-T }"
    case "$table:$key" in
      root:C-o) ctrl_o_bound=true; continue ;;
      root:WheelDownPane) down=true ;;
      root:WheelUpPane|copy-mode*:WheelUpPane|copy-mode*:WheelDownPane) ;;
      copy-mode:*|copy-mode-vi:*|root:DoubleClick1Pane|root:TripleClick1Pane)
        if [[ $action =~ $copy_pattern ]]; then
          # Check after select-word/line but before copying clears the selection.
          # Always keep the original copy action, even without a selection.
          copy=${BASH_REMATCH[2]}
          check="if-shell -F '#{&&:$agent,$selected}' { $copy ; $mark_viewed } { $copy }"
          printf '%s%s%s\n' "${line%"$copy"*}" "$check" "${line##*"$copy"}"
          continue
        fi
        case "$action" in
          'send-keys -X history-top'|'send-keys -X history-bottom') ;;
          'send-keys -X '*page-up|'send-keys -X '*page-down|'send-keys -X scroll-up'|'send-keys -X scroll-down') ;;
          *) continue ;;
        esac ;;
      *) continue ;;
    esac
    [[ $line == *'@tmux-agents-scroll'* ]] && continue
    printf '%s \\; %s\n' "$line" "$scroll_check"
  done
  # Codex copies its reply directly, without entering tmux copy mode.
  if [[ $ctrl_o_bound == false ]]; then
    printf "bind-key -T root C-o if-shell -F '%s' { send-keys C-o ; %s } { send-keys C-o }\n" \
      '#{&&:#{==:#{pane_current_command},codex},#{==:#{pane_in_mode},0}}' "$mark_viewed"
  fi
  # An unbound wheel-down event normally goes straight to the application.
  if [[ $down == false ]]; then
    printf 'bind-key -T root WheelDownPane send-keys -M \\; %s\n' "$scroll_check"
  fi
}
tmux list-keys | view_bindings | tmux source-file -
