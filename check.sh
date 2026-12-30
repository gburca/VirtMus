#!/bin/sh
# Check the format and the style of the code: check.sh [--fix]
#
# Slint's formatter is only used if there is a slint-lsp. Get the version that
# Cargo.toml has of slint from https://github.com/slint-ui/slint/releases, and
# put it in the PATH or name it in SLINT_LSP.
set -eu
cd "$(dirname "$0")"
slint=${SLINT_LSP:-slint-lsp}
failed=0

if command -v "$slint" >/dev/null; then
    for file in app/ui/*.slint; do
        if [ "${1-}" = --fix ]; then
            "$slint" format -i "$file"
        elif ! "$slint" format "$file" | diff -u "$file" -; then
            failed=1
        fi
    done
else
    echo "No slint-lsp: the format of the .slint files isn't checked" >&2
fi

if [ "${1-}" = --fix ]; then
    cargo fmt --all
else
    cargo fmt --all --check || failed=1
fi
cargo clippy --locked --workspace --all-targets -- -D warnings || failed=1

# The formatters don't break comments and texts.
if git ls-files '*.rs' '*.slint' '*.sh' | xargs grep -nE '^.{80}'; then
    echo "These lines have more than 79 characters" >&2
    failed=1
fi
exit $failed
