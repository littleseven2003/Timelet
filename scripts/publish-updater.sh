#!/usr/bin/env bash
set -euo pipefail

tag="${GITHUB_REF_NAME:?}"
repo="${GITHUB_REPOSITORY:?}"
channel="${TIMELET_RELEASE_CHANNEL:?}"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

# Retrieve a release if it exists. Other API errors must stop publishing.
read_release() {
  if gh api "$1" > "$2" 2> "$scratch/api-error"; then
    return 0
  fi
  if [[ "$(<"$scratch/api-error")" == *"(HTTP 404)"* ]]; then
    return 1
  fi
  cat "$scratch/api-error" >&2
  exit 1
}

if [[ "$channel" == beta ]]; then
  release_flags=(--prerelease --latest=false)
  manifest=beta.json
else
  release_flags=(--latest)
  manifest=latest.json
fi

if ! gh release view "$tag" --repo "$repo" --json body,publishedAt,isDraft \
  > "$scratch/release.json" 2> "$scratch/api-error"; then
  if [[ "$(<"$scratch/api-error")" != "release not found" ]]; then
    cat "$scratch/api-error" >&2
    exit 1
  fi
  gh release create "$tag" --repo "$repo" --verify-tag --draft --generate-notes "${release_flags[@]}"
  gh release view "$tag" --repo "$repo" --json body,publishedAt,isDraft > "$scratch/release.json"
fi

if [[ "$(jq -r '.isDraft' "$scratch/release.json")" == true ]]; then
  node scripts/release-updater.mjs manifest "$tag" release-files "$repo" "$scratch/release.json" "$scratch"
  gh release upload "$tag" --repo "$repo" --clobber release-files/*

  if [[ "$channel" == stable ]] &&
    read_release "repos/$repo/releases/latest" "$scratch/latest.json"; then
    current="$(jq -r '.tag_name | ltrimstr("v")' "$scratch/latest.json")"
    newer="$(node scripts/release-updater.mjs newer "$tag" "$current")"
    if [[ "$newer" == false ]]; then
      release_flags=(--latest=false)
    fi
  fi
  gh release edit "$tag" --repo "$repo" --draft=false "${release_flags[@]}"
else
  # A rerun may need to finish publishing a pointer after the release went live.
  gh release download "$tag" --repo "$repo" --pattern "$manifest" --dir release-files --clobber
fi

if [[ "$channel" == beta ]]; then
  pointer=updater-beta
  if read_release "repos/$repo/releases/tags/$pointer" "$scratch/pointer.json"; then
    if jq -e '.assets[] | select(.name == "beta.json")' "$scratch/pointer.json" >/dev/null; then
      gh release download "$pointer" --repo "$repo" --pattern beta.json --dir "$scratch"
      current="$(jq -r '.version' "$scratch/beta.json")"
      newer="$(node scripts/release-updater.mjs newer "$tag" "$current")"
      if [[ "$newer" == false ]]; then
        exit 0
      fi
    fi
    gh release upload "$pointer" --repo "$repo" --clobber release-files/beta.json
  else
    gh release create "$pointer" --repo "$repo" --target "$GITHUB_SHA" --prerelease --latest=false \
      --title "Timelet beta update feed" \
      --notes "This release contains the update manifest for the newest beta-channel build." \
      release-files/beta.json
  fi
fi
