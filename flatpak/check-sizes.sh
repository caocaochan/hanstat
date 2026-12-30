#!/usr/bin/env bash
# Checks an OSTree repository for files GitHub would refuse: it takes no file
# over 100 MiB into a repository, and warns from 50 MiB on. The published
# Flatpak repository (caocaochan/yedu-flatpak) is a Git repository, so one
# program file over the limit stops the release of every platform.
#
#   flatpak/check-sizes.sh <folder>
set -euo pipefail

dir="${1:?Usage: check-sizes.sh <folder>}"
limit=$((100 * 1024 * 1024))
warn=$((90 * 1000 * 1000))

if [ ! -d "$dir" ]; then
  echo "No such folder: $dir" >&2
  exit 1
fi

failed=false
largest=0
while IFS=$'\t' read -r size path; do
  if [ "$size" -gt "$largest" ]; then largest=$size; fi
  if [ "$size" -gt "$limit" ]; then
    echo "::error::$path has $size bytes; GitHub refuses files over $limit. Move something out of the program file."
    failed=true
  elif [ "$size" -gt "$warn" ]; then
    echo "::warning::$path has $size bytes, close to GitHub's limit of $limit."
  fi
done < <(find "$dir" -type f -printf '%s\t%P\n')

echo "Largest file: $((largest / 1000000)) MB of $((limit / 1000000)) MB allowed"
if [ "$failed" = true ]; then exit 1; fi
