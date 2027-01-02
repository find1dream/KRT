# Tells KRT where prompts and the output of commands begin.
# Load it in ~/.zshrc, after the prompt is set up:
#   [[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration zsh)"
if [[ -o interactive ]]; then
  _krt_precmd() {
    print -n "\e]133;D;$?\a"
    # Here and not once, because other functions may set the prompt again.
    [[ $PS1 == *'133;A'* ]] || PS1=$'%{\e]133;A\a%}'$PS1
    # zsh shows this behind output without a line end, before it calls any function.
    [[ ${PROMPT_EOL_MARK-} == *'133;D'* ]] ||
      PROMPT_EOL_MARK=$'%{\e]133;D;%?\a%}'${PROMPT_EOL_MARK-'%B%S%#%s%b'}
  }
  _krt_preexec() { print -n '\e]133;C\a' }
  # These do nothing if it was loaded before.
  autoload -Uz add-zsh-hook
  add-zsh-hook precmd _krt_precmd
  add-zsh-hook preexec _krt_preexec
fi
