#!/usr/bin/env bash
# Called only by publish.yml. A manual run can validate a branch but never upload.
set -euo pipefail

version=$(cargo metadata --locked --no-deps --format-version 1 |
    jq -er '.packages | select(length == 1 and .[0].name == "elf-mn1-sdk") | .[0].version')
echo "Checking elf-mn1-sdk v$version"
if [[ "$GITHUB_REF_TYPE" == tag && "$GITHUB_REF_NAME" != "v$version" ]]; then
    echo "::error::Tag must match Cargo.toml exactly (v$version)."
    exit 1
fi
if ! git merge-base --is-ancestor HEAD refs/remotes/origin/main; then
    echo "::error::Release commit must be part of main."
    exit 1
fi
