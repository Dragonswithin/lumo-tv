#!/usr/bin/env bash
# Deploys the static lumotv.org website (site/), including Lumo Remote's home
# page and privacy policy under remote/, to the Cloudflare Pages project
# "lumo-tv". Without --apply it is read-only: it checks the token, the project
# and the git state, and lists the files it would deploy.
#
# What gets deployed: site/ exactly as committed at HEAD (via git archive),
# never the working tree. HEAD must already be on origin/main, so the live
# site always matches the pushed source.
#
# Isolation: wrangler runs from a private /var/tmp/lumo-tv.* folder that is
# removed on exit. Wrangler 4 routes Pages project creation to Workers, which
# this token is not allowed to do, and a failed run writes wrangler.jsonc, a
# .gitignore block and .wrangler/ into its working directory. This script never
# creates projects (create one through the Pages REST API), and running wrangler
# outside the repo keeps such files out of it. The wrangler version is pinned so
# an update cannot silently change the behaviour.
#
# Credentials: CLOUDFLARE_API_TOKEN, if already set. Otherwise it is read with
# sudo from LUMO_CF_TOKEN_FILE (default /root/.cloudflare-lumoremote.ini,
# format "dns_cloudflare_api_token = ..."), the Lumo token with account-wide
# Pages: Edit. The token is never printed. CLOUDFLARE_ACCOUNT_ID is looked up
# from the lumoremote.app zone, which shares the account, if not set.
#
# After --apply, it fetches each page from LUMO_SITE_URL (default
# https://lumotv.org; use https://lumo-tv.pages.dev before the custom domain is
# attached) and checks it matches the committed file. Exits non-zero on any
# failed check.
set -euo pipefail

readonly PROJECT=lumo-tv
readonly ACCOUNT_ZONE=lumoremote.app
readonly SITE_URL=${LUMO_SITE_URL:-https://lumotv.org}
readonly PAGES=(
  index.html remote/index.html remote/test/index.html remote/privacy/index.html
  emulator/index.html
  remote/compatibility/index.html remote/compatibility/guide.css
  robots.txt sitemap.xml
)
readonly WRANGLER=wrangler@4.173.1
readonly API=https://api.cloudflare.com/client/v4

apply=false
case "${1:-}" in
  --apply) apply=true ;;
  "") ;;
  *) echo "usage: $0 [--apply]" >&2; exit 2 ;;
esac

repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$repo"

git fetch -q origin main
head=$(git rev-parse HEAD)
git merge-base --is-ancestor "$head" origin/main ||
  { echo "HEAD $head is not on origin/main. Push it before deploying." >&2; exit 1; }
[ -z "$(git status --porcelain -- site)" ] ||
  echo "note: site/ has uncommitted changes; they are not deployed." >&2

if [ -z "${CLOUDFLARE_API_TOKEN:-}" ]; then
  token_file=${LUMO_CF_TOKEN_FILE:-/root/.cloudflare-lumoremote.ini}
  CLOUDFLARE_API_TOKEN=$(sudo cat "$token_file" |
    sed -n 's/^[[:space:]]*dns_cloudflare_api_token[[:space:]]*=[[:space:]]*//p' | tr -d '[:space:]')
  [ -n "$CLOUDFLARE_API_TOKEN" ] || { echo "No token found in $token_file." >&2; exit 1; }
fi
export CLOUDFLARE_API_TOKEN

cf() { curl -fsS --max-time 20 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$API$1"; }

if [ -z "${CLOUDFLARE_ACCOUNT_ID:-}" ]; then
  CLOUDFLARE_ACCOUNT_ID=$(cf "/zones?name=$ACCOUNT_ZONE" |
    python3 -c 'import sys, json; print(json.load(sys.stdin)["result"][0]["account"]["id"])')
fi
export CLOUDFLARE_ACCOUNT_ID

cf "/accounts/$CLOUDFLARE_ACCOUNT_ID/pages/projects/$PROJECT" >/dev/null ||
  { echo "Pages project $PROJECT is missing or the token cannot read it." >&2; exit 1; }

work=$(mktemp -d /var/tmp/lumo-tv.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
git archive "$head" site | tar -x -C "$work"

echo "commit:  $head"
echo "project: $PROJECT -> $SITE_URL"
(cd "$work/site" && find . -type f | sort | sed 's|^\./|  |')

if ! $apply; then
  echo "dry run: nothing deployed. Re-run with --apply to deploy."
  exit 0
fi

(
  cd "$work/site"
  WRANGLER_SEND_METRICS=false npx -y "$WRANGLER" pages deploy . \
    --project-name "$PROJECT" --branch main \
    --commit-hash "$head" --commit-message "$(git -C "$repo" log -1 --format=%s "$head")" \
    --commit-dirty=false
)

for page in "${PAGES[@]}"; do
  url="$SITE_URL/${page%index.html}"
  # A generic Accept header can miss scripts the CDN adds for browsers.
  accept='*/*'
  if [[ $page == remote/*.html ]]; then
    accept='text/html,application/xhtml+xml'
  fi
  if curl -fsS --compressed --max-time 15 -H "Accept: $accept" "$url" | cmp -s - "$work/site/$page"; then
    echo "verified: $url"
  else
    echo "MISMATCH: $url does not serve the committed $page (the edge may still be updating)" >&2
    exit 1
  fi
done
