#!/bin/sh
# PreToolUse hook: refuse new Python. Scripts are xtask (Rust), Go or shell.
# Blocks Write/Edit of any *.py file and Bash that writes one or runs `python -c`.
in=$(cat)
tool=$(printf '%s' "$in" | jq -r '.tool_name // empty')
case "$tool" in
  Write|Edit|MultiEdit|NotebookEdit)
    path=$(printf '%s' "$in" | jq -r '.tool_input.file_path // .tool_input.notebook_path // empty')
    case "$path" in
      *.py|*.ipynb) ;;
      *) exit 0 ;;
    esac ;;
  Bash)
    cmd=$(printf '%s' "$in" | jq -r '.tool_input.command // empty')
    printf '%s' "$cmd" | grep -Eq '>>? *[^ ;|&>]*\.py\b|tee( +-a)? +[^ ;|&]*\.py\b|touch +[^;|&]*\.py\b|(cp|mv) +[^;|&]* [^ ;|&]*\.py *($|[;&|])|(^|[;&|(]) *(env +)?python3?( +-I)? +(-c|- *<<|<<)'|| exit 0 ;;
  *) exit 0 ;;
esac
echo "No Python in h2recomp. Write it as an xtask subcommand (Rust), a Go program, or shell. Port an existing .py instead of editing it (AGENTS.md, 'No Python')." >&2
exit 2
