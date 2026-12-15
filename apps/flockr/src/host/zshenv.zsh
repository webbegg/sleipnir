# Flockr's zsh integration (Ghostty's pattern). Flockr starts zsh with ZDOTDIR on this folder;
# this file hands ZDOTDIR back to the user, runs their .zshenv, and, in an interactive shell,
# reports the current folder before each prompt (OSC 7) so new panes start there.
if [[ -n "${FLOCKR_USER_ZDOTDIR+X}" ]]; then
  ZDOTDIR="$FLOCKR_USER_ZDOTDIR"
  builtin unset FLOCKR_USER_ZDOTDIR
else
  builtin unset ZDOTDIR
fi

# Sourced at the top level, not in a function, so what it sets stays global.
_flockr_zshenv="${ZDOTDIR:-$HOME}/.zshenv"
[[ -r "$_flockr_zshenv" ]] && builtin source -- "$_flockr_zshenv"
builtin unset _flockr_zshenv

if [[ -o interactive ]]; then
  # The folder as a file URI: every byte but [A-Za-z0-9/._~-] percent-encoded.
  _flockr_osc7() {
    builtin emulate -L zsh -o extendedglob
    local LC_ALL=C
    builtin printf '\e]7;file://%s%s\a' "$HOST" "${PWD//(#m)[^A-Za-z0-9\/._~-]/%${(l:2::0:)$(( [##16] #MATCH ))}}"
  }
  builtin typeset -ag precmd_functions
  precmd_functions+=(_flockr_osc7)
fi
