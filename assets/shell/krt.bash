# Tells KRT where prompts and the output of commands begin. Needs bash 5.1 or later.
# Load it in ~/.bashrc, after the prompt is set up:
#   [[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration bash)"
if [[ $- == *i* ]] && ((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 501)); then
  # The first one, for the status of the command. bash restores it for the next ones.
  _krt_end() { printf '\e]133;D;%s\a' "$?"; }
  # The last one, because others may set the prompt each time.
  _krt_prompt() { [[ $PS1 == *'133;A'* ]] || PS1='\[\e]133;A\a\]'$PS1; }
  # Anything may have happened to the list since it was loaded before.
  _krt_others=()
  for _krt_one in "${PROMPT_COMMAND[@]-}"; do
    if [[ -n $_krt_one && $_krt_one != _krt_end && $_krt_one != _krt_prompt ]]; then
      _krt_others+=("$_krt_one")
    fi
  done
  unset PROMPT_COMMAND
  PROMPT_COMMAND=(_krt_end "${_krt_others[@]}" _krt_prompt)
  unset _krt_others _krt_one
  [[ ${PS0-} == *'133;C'* ]] || PS0='\e]133;C\a'${PS0-}
fi
