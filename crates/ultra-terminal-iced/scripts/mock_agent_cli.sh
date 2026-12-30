#!/bin/sh

mode="${1:---new}"
session_id="${2:-fixture-live-session}"

printf '\033[38;2;198;160;246mFixture Agent\033[0m  \033[2m%s · %s\033[0m\r\n' "$mode" "$session_id"
printf 'This harmless local CLI proves Agent tabs use the shared PTY runtime.\r\n'
printf 'Type text and press Return. Type \033[1mexit\033[0m to leave the process resumable.\r\n\r\n'

while true; do
    printf '\033[38;2;166;218;149magent ❯\033[0m '
    if ! IFS= read -r input; then
        printf '\r\nAgent input closed.\r\n'
        exit 0
    fi
    case "$input" in
        exit)
            printf 'Fixture Agent exited cleanly. Use Resume to start it again.\r\n'
            exit 0
            ;;
        color)
            printf '\033[31mred\033[0m \033[32mgreen\033[0m \033[34mblue\033[0m \033[38;2;243;139;168mtruecolor\033[0m\r\n'
            ;;
        lines)
            line=1
            while [ "$line" -le 80 ]; do
                printf 'scrollback line %02d · session %s\r\n' "$line" "$session_id"
                line=$((line + 1))
            done
            ;;
        *)
            printf 'received: %s\r\n' "$input"
            ;;
    esac
done
