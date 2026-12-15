#!/usr/bin/env bash
# Mouse, keys and screenshots for queue-desktop.cjs on X11.
# Needs a window manager, xdotool, wmctrl and imagemagick.
pid=0
window() { xdotool search --onlyvisible --pid "$pid" --name '^Better Code$' | head -1; }
at() { # X Y in the window; a negative Y counts from the bottom
  local id y=$2
  id=$(window)
  ((y >= 0)) || y=$(($(xdotool getwindowgeometry --shell "$id" | sed -n 's/^HEIGHT=//p') + y))
  xdotool mousemove --window "$id" "$(($1 - 1))" "$y"; sleep 0.03
  xdotool mousemove --window "$id" "$1" "$y"; sleep 0.06
}
while read -r command rest; do
  # shellcheck disable=SC2086
  case "$command" in
    pid) pid=$rest ;;
    window) [[ -n $(window) ]] ;;
    activate) wmctrl -i -a "$(window)" ;;
    move) at $rest ;;
    click) at $rest && xdotool click 1 ;;
    type) xdotool type --delay 15 -- "$rest" ;;
    enter) xdotool key Return ;;
    all) xdotool key ctrl+a ;;
    close) wmctrl -i -c "$(window)" ;;
    shot) import -window "$(window)" "$rest" ;;
    *) false ;;
  esac >/dev/null 2>&1 && echo ok || echo no
done
