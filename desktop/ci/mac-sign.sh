#!/bin/bash
# Signs the Mac app with one certificate of our own, the same for every release. macOS ties Accessibility, Screen Recording and microphone
# permissions to the signature: an ad-hoc signed app is a new app to it after every update, one signed with the same certificate is not.
# This is not an Apple certificate: the first open can still show a system warning.
#   mac-sign.sh build <build command...>   the command runs with the key in a keychain of its own, removed afterwards whatever happens
#   mac-sign.sh dmg <file>                 makes the disk image one without a signature: macOS can block one signed without an Apple
#                                          certificate, and opens an unsigned one
#   mac-sign.sh check <app>                the app and its helper carry exactly this certificate
# The key comes from MAC_SIGNING_P12 (base64) and MAC_SIGNING_PASSWORD. Without it the app is signed ad hoc, except in the repository
# that publishes the releases: there the build stops.
set -euo pipefail
CERT=54AD5C175562A3F808801D2CB8818EB9BF3AC063        # SHA-1 of the public certificate; another key would ask everyone for the permissions again
HOME_REPO=valnivo-labs/valnivo-crew-app
mode="${1:-}"; shift || true

case "$mode" in
check)
  app="$1"
  codesign --verify --deep --strict --all-architectures "$app"
  for f in "$app" "$app"/Contents/MacOS/*; do
    # macOS itself tests the certificate, for Apple silicon and Intel; the rule it will remember must name it too (an ad-hoc one names the build)
    codesign --verify --strict --all-architectures -R="certificate leaf = H\"$CERT\"" "$f" && codesign -d -r- "$f" 2>/dev/null | grep -qi "certificate [a-z]* = H\"$CERT\"" \
      || { echo "not signed with the release certificate: $f" >&2; exit 1; }
    echo "signed with the release certificate: ${f##*/}"
  done ;;
dmg)
  if codesign -d "$1" 2>/dev/null; then              # codesign cannot remove it from a disk image: a fresh copy of the image has none
    hdiutil convert -quiet "$1" -format UDZO -imagekey zlib-level=9 -o "$1.plain.dmg"; mv -f "$1.plain.dmg" "$1"
  fi
  if codesign -d "$1" 2>/dev/null; then echo "the disk image is still signed: $1" >&2; exit 1; fi
  hdiutil verify -quiet "$1"; echo "disk image without a signature, intact: ${1##*/}" ;;
build)
  if [ -z "${MAC_SIGNING_P12:-}" ]; then
    if [ "${GITHUB_REPOSITORY:-}" = "$HOME_REPO" ]; then echo "The Mac signing key is missing: no release without it (MAC_SIGNING_P12)." >&2; exit 1; fi
    echo "No Mac signing key: the app is signed ad hoc, so macOS asks for its permissions again after an update."
    exec "$@"
  fi
  tmp="$(mktemp -d)"; chain="$tmp/sign.keychain-db"; pass="$(openssl rand -hex 24)"; before=()
  while IFS= read -r l; do l="${l#*\"}"; before+=("${l%\"*}"); done < <(security list-keychains -d user)
  clean() { security delete-keychain "$chain" 2>/dev/null || true; rm -rf "$tmp"; security list-keychains -d user -s ${before[@]+"${before[@]}"} || true; }
  trap clean EXIT; trap 'exit 130' INT TERM HUP
  (umask 077; printf %s "$MAC_SIGNING_P12" | base64 -D > "$tmp/k.p12")
  security create-keychain -p "$pass" "$chain"; security set-keychain-settings "$chain"; security unlock-keychain -p "$pass" "$chain"
  security import "$tmp/k.p12" -f pkcs12 -k "$chain" -P "${MAC_SIGNING_PASSWORD:-}" -T /usr/bin/codesign >/dev/null
  rm -f "$tmp/k.p12"; unset MAC_SIGNING_P12 MAC_SIGNING_PASSWORD
  security find-identity "$chain" | grep -q "$CERT" || { echo "The Mac signing key is not the release key." >&2; exit 1; }
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$pass" "$chain" >/dev/null
  security list-keychains -d user -s "$chain" ${before[@]+"${before[@]}"}
  "$@" --config "{\"bundle\":{\"macOS\":{\"signingIdentity\":\"$CERT\"}}}" ;;
*) echo "usage: mac-sign.sh build <command...> | dmg <file> | check <app>" >&2; exit 2 ;;
esac
