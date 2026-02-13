# Joitty shell integration for Fish
# Source this file in your config.fish: source /path/to/joitty.fish
#
# Provides:
#   - OSC 133 prompt marking (prompt start/end, command start/end)
#   - OSC 7 working directory reporting
#   - Window title updates

# Guard against double-sourcing.
if set -q JOITTY_SHELL_INTEGRATION
    return
end
set -gx JOITTY_SHELL_INTEGRATION 1

# OSC 133 prompt marking and OSC 7 CWD reporting.

function __joitty_prompt_start --on-event fish_prompt
    printf '\e]133;A\a'
end

function __joitty_prompt_end --on-event fish_prompt
    # This runs after the prompt is displayed.
    # Fish doesn't have a direct "after prompt" hook, so we embed it
    # in the prompt function below.
end

function __joitty_command_start --on-event fish_preexec
    printf '\e]133;C\a'
end

function __joitty_command_end --on-event fish_postexec
    printf '\e]133;D;%d\a' $status
end

function __joitty_report_cwd --on-variable PWD
    printf '\e]7;file://%s%s\a' (hostname) $PWD
end

# Initial CWD report.
__joitty_report_cwd

# Set window title.
function __joitty_set_title --on-event fish_prompt
    printf '\e]2;%s@%s: %s\a' $USER (hostname) (string replace $HOME '~' $PWD)
end

# Wrap the fish_prompt function to add prompt end marker.
# We save the original and call it, then emit prompt end.
if functions -q __joitty_original_fish_prompt
    # Already wrapped — skip.
else if functions -q fish_prompt
    functions -c fish_prompt __joitty_original_fish_prompt
    function fish_prompt
        # Emit prompt start.
        printf '\e]133;A\a'
        # Run the original prompt.
        __joitty_original_fish_prompt
        # Emit prompt end.
        printf '\e]133;B\a'
    end
end

# Sudo wrapper: preserve TERM, COLORTERM, and TERMINFO through sudo.
function joitty-sudo
    set -l env_args TERM=$TERM COLORTERM=$COLORTERM
    if set -q TERMINFO
        set env_args $env_args TERMINFO=$TERMINFO
    end
    command sudo $env_args $argv
end
