#!/usr/bin/env bash
# Upload a release's feature tour pictures to updates.socode.dev.
#   SOCODE_APPCAST_TOKEN=… scripts/upload-tour-images.sh 0.2.0 path/to/pictures
# Reads the picture names from whats-new/<version>.md (tour.images), uploads
# <folder>/<name>.webp for each with the appcast token (the updates Worker's
# APPCAST_TOKEN), then checks that every one is served. Uploading again
# replaces a picture; the app keeps a downloaded copy, so a replaced picture
# reaches only installs that have not shown the tour yet.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ $# -ne 2 ]; then
  echo 'usage: scripts/upload-tour-images.sh <version> <folder of .webp pictures>' >&2
  exit 2
fi
version="$1"
folder="$2"
notes="whats-new/$version.md"
base="${SOCODE_UPDATES_URL:-https://updates.socode.dev}"
if [ -z "${SOCODE_APPCAST_TOKEN:-}" ]; then
  echo 'Set SOCODE_APPCAST_TOKEN to the updates Worker'"'"'s APPCAST_TOKEN.' >&2
  exit 1
fi
if [ ! -f "$notes" ]; then
  echo "$notes is missing." >&2
  exit 1
fi

names="$(cargo run --quiet --manifest-path crates/socode-gpui/Cargo.toml --profile native-dev \
  -p socode-core --bin socode-whats-new -- tour-images "$notes")"
if [ -z "$names" ]; then
  echo "$notes has no tour pictures." >&2
  exit 1
fi

# Every picture first, so a missing one uploads nothing.
for name in $names; do
  file="$folder/$name.webp"
  if [ ! -f "$file" ]; then
    echo "$file is missing." >&2
    exit 1
  fi
  if [ "$(head -c 4 "$file")" != RIFF ] || [ "$(dd if="$file" bs=1 skip=8 count=4 2>/dev/null)" != WEBP ]; then
    echo "$file is not a WebP picture." >&2
    exit 1
  fi
done

for name in $names; do
  file="$folder/$name.webp"
  curl --fail-with-body -sS -X PUT \
    -H "Authorization: Bearer $SOCODE_APPCAST_TOKEN" \
    -H 'Content-Type: image/webp' \
    --data-binary "@$file" \
    "$base/v1/tour/$version/$name.webp"
  echo "uploaded $name ($(wc -c < "$file" | tr -d ' ') bytes)"
done

for name in $names; do
  url="$base/tour/$version/$name.webp"
  curl -sfI "$url" > /dev/null || { echo "$url is not served." >&2; exit 1; }
done
echo "All $(echo "$names" | wc -l | tr -d ' ') pictures of the $version tour are served."
