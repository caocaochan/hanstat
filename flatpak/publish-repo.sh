#!/usr/bin/env bash
# Publishes a built Flatpak OSTree repository to a GitHub Pages repository
# (by default caocaochan/yedu-flatpak, branch gh-pages) and writes
# hanstat.flatpakref for attaching to the GitHub Release.
#
# Required environment variables:
#   FLATPAK_GPG_PRIVATE_KEY  ASCII-armored GPG private key (no passphrase)
#   FLATPAK_DEPLOY_KEY       SSH private deploy key with write access on FLATPAK_REPO
#   RELEASE_TAG              Version tag being published (e.g. 2026.12.01.05)
#
# Optional environment variables:
#   FLATPAK_REPO             owner/repo hosting Pages (default: caocaochan/yedu-flatpak)
#   FLATPAK_PAGES_URL        Public base URL (default: https://caocaochan.github.io/yedu-flatpak)
#   BUILD_REPO_DIR           Path to unsigned build OSTree repo (default: build-repo)
#   OUT_DIR                  Where to write hanstat.flatpakref (default: dist)
set -euo pipefail

APP_ID="io.github.caocaochan.hanstat"
BRANCH="stable"
ARCH="x86_64"
REF="app/${APP_ID}/${ARCH}/${BRANCH}"

FLATPAK_REPO="${FLATPAK_REPO:-caocaochan/yedu-flatpak}"
FLATPAK_PAGES_URL="${FLATPAK_PAGES_URL:-https://caocaochan.github.io/yedu-flatpak}"
FLATPAK_PAGES_URL="${FLATPAK_PAGES_URL%/}"
BUILD_REPO_DIR="${BUILD_REPO_DIR:-build-repo}"
OUT_DIR="${OUT_DIR:-dist}"

: "${FLATPAK_GPG_PRIVATE_KEY:?FLATPAK_GPG_PRIVATE_KEY secret is not set}"
: "${FLATPAK_DEPLOY_KEY:?FLATPAK_DEPLOY_KEY secret is not set}"
: "${RELEASE_TAG:?RELEASE_TAG is not set}"

if [ ! -f "${BUILD_REPO_DIR}/config" ]; then
  echo "Expected an OSTree repo at ${BUILD_REPO_DIR}" >&2
  exit 1
fi

WORKDIR=$(mktemp -d)
GNUPGHOME="${WORKDIR}/gnupg"
PAGES_DIR="${WORKDIR}/pages"
mkdir -p "$GNUPGHOME" "$PAGES_DIR" "$OUT_DIR"
chmod 700 "$GNUPGHOME"
export GNUPGHOME

cleanup() {
  rm -rf "$WORKDIR"
}
trap cleanup EXIT

# Import the signing key and extract its fingerprint and base64-encoded public key.
printf '%s\n' "$FLATPAK_GPG_PRIVATE_KEY" | gpg --batch --import
GPG_KEY_ID=$(gpg --list-secret-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')
if [ -z "$GPG_KEY_ID" ]; then
  echo "No secret GPG key found after import" >&2
  exit 1
fi
GPG_PUB_B64=$(gpg --export "$GPG_KEY_ID" | base64 -w 0)
if [ -z "$GPG_PUB_B64" ]; then
  echo "Failed to export GPG public key" >&2
  exit 1
fi
echo "Using GPG key: ${GPG_KEY_ID}"

# Authenticate Git over SSH via the repo-scoped deploy key.
SSH_KEY="${WORKDIR}/deploy_key"
printf '%s\n' "$FLATPAK_DEPLOY_KEY" > "$SSH_KEY"
chmod 600 "$SSH_KEY"
export GIT_SSH_COMMAND="ssh -i ${SSH_KEY} -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=${WORKDIR}/known_hosts"
REMOTE_URL="git@github.com:${FLATPAK_REPO}.git"

# Pull the existing OSTree repo from gh-pages if it already exists so new commits
# chain onto the previous commit and static deltas stay small. Using ls-remote
# without --exit-code fails fast on auth/repo errors instead of wiping history.
GH_PAGES_REF=$(git ls-remote --heads "$REMOTE_URL" gh-pages)
if [ -n "$GH_PAGES_REF" ]; then
  echo "Cloning existing gh-pages from ${FLATPAK_REPO}"
  git clone --depth 1 --branch gh-pages "$REMOTE_URL" "$PAGES_DIR"
  rm -rf "${PAGES_DIR}/.git"
else
  echo "No existing gh-pages branch in ${FLATPAK_REPO}; initializing a fresh OSTree repo"
fi

if [ ! -f "${PAGES_DIR}/repo/config" ]; then
  mkdir -p "${PAGES_DIR}/repo"
  ostree init --repo="${PAGES_DIR}/repo" --mode=archive
else
  # Git strips empty directories (such as refs/remotes, refs/mirrors, extensions,
  # state, tmp/cache), which causes `flatpak build-update-repo` to fail with
  # `opendir(refs/remotes): No such file or directory`. Recreate the exact
  # directory skeleton from a fresh `ostree init` without adding placeholder
  # files (OSTree treats files under refs/ as refs).
  SKELETON_DIR="${WORKDIR}/ostree-skeleton"
  mkdir -p "$SKELETON_DIR"
  ostree init --repo="$SKELETON_DIR" --mode=archive
  while IFS= read -r dir; do
    mkdir -p "${PAGES_DIR}/repo/${dir}"
  done < <(cd "$SKELETON_DIR" && find . -mindepth 1 -type d)
fi

# Commit the newly built app into the published repo (chaining onto the prior commit)
# and sign it with our GPG key.
flatpak build-commit-from \
  --src-repo="$BUILD_REPO_DIR" \
  --src-ref="$REF" \
  --gpg-homedir="$GNUPGHOME" \
  --gpg-sign="$GPG_KEY_ID" \
  --subject="夜读 ${RELEASE_TAG}" \
  "${PAGES_DIR}/repo" \
  "$REF"

# The delta from the previous version. `flatpak build-update-repo` below leaves
# files over 1 MB out of its deltas, which is all of our program, but keeps a
# delta that is already there. Without one, updates still work: they fetch the
# changed files whole. Sizes are in MB; the program is larger than the default
# limit of 128 for comparing two versions of a file.
if PREVIOUS=$(ostree rev-parse --repo="${PAGES_DIR}/repo" "${REF}^" 2>/dev/null); then
  echo "Making the delta from ${PREVIOUS}"
  ostree static-delta generate \
    --repo="${PAGES_DIR}/repo" \
    --min-fallback-size=0 \
    --max-bsdiff-size=1024 \
    --from="$PREVIOUS" \
    --to="$REF" \
    || echo "::warning::No delta for this Flatpak release; updates fetch whole files."
fi

# Refresh AppStream branches, summary + signature, static deltas, and prune old
# commits so the repo stays small while preserving delta updates for recent versions.
flatpak build-update-repo \
  --title="夜读" \
  --prune \
  --prune-depth=3 \
  --generate-static-deltas \
  --gpg-homedir="$GNUPGHOME" \
  --gpg-sign="$GPG_KEY_ID" \
  "${PAGES_DIR}/repo"

# Disable Jekyll so GitHub Pages serves OSTree files cleanly.
touch "${PAGES_DIR}/.nojekyll"
cp assets/icons/default/icon.png "${PAGES_DIR}/icon.png"

cat > "${PAGES_DIR}/hanstat.flatpakref" <<EOF
[Flatpak Ref]
Title=夜读
Name=${APP_ID}
Branch=${BRANCH}
Url=${FLATPAK_PAGES_URL}/repo
IsRuntime=false
SuggestRemoteName=hanstat
RuntimeRepo=https://dl.flathub.org/repo/flathub.flatpakrepo
GPGKey=${GPG_PUB_B64}
EOF

cat > "${PAGES_DIR}/hanstat.flatpakrepo" <<EOF
[Flatpak Repo]
Title=夜读
Url=${FLATPAK_PAGES_URL}/repo
Homepage=https://github.com/caocaochan/hanstat
Comment=Read books and see how much of each you know
Icon=${FLATPAK_PAGES_URL}/icon.png
GPGKey=${GPG_PUB_B64}
EOF

cat > "${PAGES_DIR}/index.html" <<EOF
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>夜读 Flatpak Repository</title>
  <style>
    body { font-family: system-ui, sans-serif; max-width: 42rem; margin: 3rem auto; padding: 0 1rem; line-height: 1.6; }
    code, pre { background: #f4f4f6; border-radius: 4px; }
    code { padding: 0.15em 0.35em; }
    pre { padding: 0.75rem 1rem; overflow-x: auto; }
  </style>
</head>
<body>
  <h1>夜读 Flatpak Repository</h1>
  <p>Latest release: <strong>${RELEASE_TAG}</strong></p>
  <p>Install from the command line:</p>
  <pre><code>flatpak install --user ${FLATPAK_PAGES_URL}/hanstat.flatpakref</code></pre>
  <p>Or download <a href="hanstat.flatpakref"><code>hanstat.flatpakref</code></a> and open it in your software centre.</p>
  <p>Updates arrive automatically via <code>flatpak update</code> or your desktop software centre.</p>
</body>
</html>
EOF

bash flatpak/check-sizes.sh "$PAGES_DIR"

# Push as a single orphan commit so Git history never accumulates old binary blobs
# (OSTree history up to --prune-depth=3 lives inside repo/).
(
  cd "$PAGES_DIR"
  git init -b gh-pages
  git config user.name "github-actions[bot]"
  git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
  git add -A
  git commit -q -m "Publish 夜读 ${RELEASE_TAG}"
  git push --force "$REMOTE_URL" gh-pages:gh-pages
)

cp "${PAGES_DIR}/hanstat.flatpakref" "${OUT_DIR}/hanstat.flatpakref"
echo "Published 夜读 ${RELEASE_TAG} to ${FLATPAK_PAGES_URL}/repo"
