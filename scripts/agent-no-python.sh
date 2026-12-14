#!/bin/sh
# PreToolUse hook: refuse new Python. Scripts are xtask (Rust), Go or shell.
# Blocks Write/Edit of any *.py file, and Bash that writes one or runs
# python, pip or uv at all.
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
    printf '%s' "$cmd" | grep -Eq '>>? *[^ ;|&>]*\.py\b|tee( +-a)? +[^ ;|&]*\.py\b|touch +[^;|&]*\.py\b|(cp|mv) +[^;|&]* [^ ;|&]*\.py *($|[;&|])|(^|[;&|(`]|\$\(|&&|\|\|) *(env +([A-Za-z_][A-Za-z0-9_]*=[^ ]* +)*|([A-Za-z_][A-Za-z0-9_]*=[^ ]* +)+|exec +|nice( +-n +[0-9]+)? +|/usr/bin/|/opt/homebrew/bin/)?(python|python3(\.[0-9]+)?|pip3?|uv|uvx)( |$)'|| exit 0 ;;
  *) exit 0 ;;
esac
echo "No Python in h2recomp. Write it as an xtask subcommand (Rust), a Go program, or shell. Port an existing .py instead of editing it (AGENTS.md, 'No Python')." >&2
exit 2
