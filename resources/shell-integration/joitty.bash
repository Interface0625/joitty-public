# Joitty shell integration for Bash
# Source this file in your .bashrc: source /path/to/joitty.bash
#
# Provides:
#   - OSC 133 prompt marking (prompt start/end, command start/end)
#   - OSC 7 working directory reporting
#   - Window title updates

# Guard against double-sourcing.
[[ -n "$JOITTY_SHELL_INTEGRATION" ]] && return
export JOITTY_SHELL_INTEGRATION=1

# OSC 133 prompt marking.
# A = prompt start, B = prompt end, C = command start, D = command end
__joitty_prompt_start() {
    printf '\e]133;A\a'
}

__joitty_prompt_end() {
    printf '\e]133;B\a'
}

__joitty_command_start() {
    printf '\e]133;C\a'
}

__joitty_command_end() {
    printf '\e]133;D;%s\a' "$?"
}

# OSC 7: report working directory.
__joitty_report_cwd() {
    printf '\e]7;file://%s%s\a' "${HOSTNAME}" "${PWD}"
}

# Set window title to "user@host: dir".
__joitty_set_title() {
    printf '\e]2;%s@%s: %s\a' "${USER}" "${HOSTNAME}" "${PWD/#$HOME/~}"
}

# Combine all updates into the prompt.
__joitty_precmd() {
    local exit_code=$?
    __joitty_command_end
    __joitty_report_cwd
    __joitty_set_title
    __joitty_prompt_start
    return $exit_code
}

__joitty_preexec() {
    __joitty_command_start
}

# Install prompt hooks.
# Use PROMPT_COMMAND for precmd and DEBUG trap for preexec.
if [[ -z "$__joitty_installed" ]]; then
    __joitty_installed=1

    # Append our precmd to PROMPT_COMMAND.
    if [[ -n "$PROMPT_COMMAND" ]]; then
        PROMPT_COMMAND="__joitty_precmd;${PROMPT_COMMAND}"
    else
        PROMPT_COMMAND="__joitty_precmd"
    fi

    # Use DEBUG trap for preexec (command start).
    # Only fire once per command, not for each pipeline element.
    __joitty_preexec_fired=0
    trap '__joitty_debug_trap' DEBUG
    __joitty_debug_trap() {
        # Skip if inside PROMPT_COMMAND.
        [[ "$BASH_COMMAND" == "__joitty_precmd"* ]] && return
        if [[ "$__joitty_preexec_fired" == "0" ]]; then
            __joitty_preexec_fired=1
            __joitty_preexec
        fi
    }

    # Reset the preexec guard before each prompt.
    PROMPT_COMMAND="__joitty_preexec_fired=0;${PROMPT_COMMAND}"

    # Mark prompt end after PS1 is displayed.
    PS1="${PS1}\[\$(__joitty_prompt_end)\]"
fi

# Sudo wrapper: preserve TERM, COLORTERM, and TERMINFO through sudo.
# This prevents "unknown terminal type" errors when using custom terminfo entries.
joitty-sudo() {
    command sudo TERM="$TERM" COLORTERM="$COLORTERM" \
        ${TERMINFO:+TERMINFO="$TERMINFO"} "$@"
}
