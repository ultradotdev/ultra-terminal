
# Session-only bindings. Keep history, undo, completion and text inside ZLE.
autoload -Uz add-zle-hook-widget
_ut_prompt_state() {
  local -i pos=-1
  if [[ $CONTEXT == start && ($KEYMAP == main || $KEYMAP == emacs) ]]; then
    pos=$CURSOR
  fi
  builtin printf '\037{"event":"prompt","id":"__ID__","cursor":%d}\037' "$pos"
}
_ut_prompt_end() {
  builtin printf '\037{"event":"prompt","id":"__ID__","cursor":-1}\037'
}
_ut_newline() { LBUFFER+=$'\n' }
zle -N _ut_newline
# Private sequences in the Emacs map only. Leave vi and user keymaps alone.
bindkey -M emacs '^[[9113~' _ut_newline
bindkey -M emacs '^[[9114~' .undo
bindkey -M emacs '^[[9115~' .redo
bindkey -M emacs '^[[9116~' .beginning-of-line
bindkey -M emacs '^[[9117~' .end-of-line
bindkey -M emacs '^[[9118~' .backward-word
bindkey -M emacs '^[[9119~' .forward-word
if [[ $(bindkey -lL main) == *'emacs main' ]]; then
  add-zle-hook-widget line-pre-redraw _ut_prompt_state
  add-zle-hook-widget line-finish _ut_prompt_end
fi
