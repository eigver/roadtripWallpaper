#!/usr/bin/env bash
set -uo pipefail

required_missing=0

check_command() {
  local name="$1" required="${2:-required}"
  if command -v "$name" >/dev/null 2>&1; then
    printf 'OK   %-24s %s\n' "$name" "$(command -v "$name")"
  else
    printf '%-5s %-24s\n' "MISS" "$name"
    [[ "$required" == "required" ]] && required_missing=$((required_missing + 1))
  fi
}

check_pkg() {
  local name="$1" required="${2:-required}"
  if pkg-config --exists "$name" 2>/dev/null; then
    printf 'OK   %-24s %s\n' "$name" "$(pkg-config --modversion "$name")"
  else
    printf '%-5s %-24s\n' "MISS" "$name (pkg-config)"
    [[ "$required" == "required" ]] && required_missing=$((required_missing + 1))
  fi
}

printf '== Required tools ==\n'
check_command rustc
check_command cargo
check_command pkg-config
check_command git optional

printf '\n== Wayland / Hyprland ==\n'
check_command hyprctl optional
check_command wayland-info optional

printf '\n== Required development libraries ==\n'
check_pkg gtk4
check_pkg gtk4-layer-shell-0
check_pkg cairo
check_pkg glib-2.0

printf '\n== Optional graphics diagnostics ==\n'
check_command vulkaninfo optional
check_command glxinfo optional
check_command nvidia-smi optional
check_pkg wayland-client optional
check_pkg wayland-protocols optional
check_pkg xkbcommon optional

printf '\n== Rust versions ==\n'
if command -v rustc >/dev/null 2>&1; then rustc --version; fi
if command -v cargo >/dev/null 2>&1; then cargo --version; fi

printf '\n'
if (( required_missing > 0 )); then
  printf 'Result: %d required tool/library item(s) missing.\n' "$required_missing"
  exit 1
fi
printf 'Result: required build dependencies are present.\n'
