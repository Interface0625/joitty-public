# Joitty shell integration for Zsh
# Source this file in your .zshrc: source /path/to/joitty.zsh
#
# Provides:
#   - OSC 133 prompt marking (prompt start/end, command start/end)
#   - OSC 7 working directory reporting
#   - Window title updates

# Guard against double-sourcing.
[[ -n "$JOITTY_SHELL_INTEGRATION" ]] && return
export JOITTY_SHELL_INTEGRATION=1

# OSC 133 prompt marking.
__joitty_prompt_start() {
    print -Pn '\e]133;A\a'
}

__joitty_prompt_end() {
    print -Pn '\e]133;B\a'
}

__joitty_command_start() {
    print -Pn '\e]133;C\a'
}

__joitty_command_end() {
    print -Pn '\e]133;D;%?\a'
}

# OSC 7: report working directory.
__joitty_report_cwd() {
    print -Pn '\e]7;file://%m%d\a'
}

# Set window title.
__joitty_set_title() {
    print -Pn '\e]2;%n@%m: %~\a'
}

# Zsh hooks.
__joitty_precmd() {
    __joitty_command_end
    __joitty_report_cwd
    __joitty_set_title
    __joitty_prompt_start
}

__joitty_preexec() {
    __joitty_command_start
}

# Install hooks using Zsh's add-zsh-hook if available.
if (( $+functions[add-zsh-hook] )); then
    add-zsh-hook precmd __joitty_precmd
    add-zsh-hook preexec __joitty_preexec
else
    autoload -Uz add-zsh-hook
    add-zsh-hook precmd __joitty_precmd
    add-zsh-hook preexec __joitty_preexec
fi

# Mark prompt end after PS1 is displayed.
# Use a prompt expansion that runs after the prompt is printed.
PS1="${PS1}%{$(__joitty_prompt_end)%}"

# Sudo wrapper: preserve TERM, COLORTERM, and TERMINFO through sudo.
joitty-sudo() {
    command sudo TERM="$TERM" COLORTERM="$COLORTERM" \
        ${TERMINFO:+TERMINFO="$TERMINFO"} "$@"
}
