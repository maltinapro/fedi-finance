#!/usr/bin/env bash
# Applies the FediFinance branding to a Rauthy instance (idempotent, E22-08, docs/identity.md "Anmeldeseite").
#
#   PROVISION_KEY_SECRET=<secret> apply-branding.sh <rauthy-base-url>     e.g. http://localhost:8081
#
# Uses the API key "fedifinance-provision" (Clients read/update, see render-bootstrap.sh) to set
#   - the theme (Material Design 3 colours, light and dark) of the app client and of Rauthy's own client "rauthy"
#     (account page and e-mails take the colours of "rauthy"),
#   - the logo (mascot and network of assets/logo.svg) and the favicon of both clients.
# The watermark and the card/button shapes are not part of Rauthy's theme; the branding proxy adds them (login.css).
#
# Optional: LOGO_FILE (default: assets/logo.svg of this repository, 1024 x 1024), CLIENTS (default
# "fedifinance-app rauthy").
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "${PROVISION_KEY_SECRET:-}" ]; then
  echo "usage: PROVISION_KEY_SECRET=<secret> $0 <rauthy-base-url>" >&2
  exit 2
fi
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
base=${1%/}/auth/v1
auth="Authorization: API-Key fedifinance-provision\$${PROVISION_KEY_SECRET}"
logo=${LOGO_FILE:-$here/../../assets/logo.svg}
clients=${CLIENTS:-fedifinance-app rauthy}

# The login page shows the logo in a small square: crop to mascot and network (the box of .shell-logo in the app).
# Portable (GNU and BSD/macOS): a temp directory instead of `mktemp --suffix`, the file keeps its .svg name.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mark=$tmp/logo.svg
sed -E 's/(<svg [^>]*)width="1024" height="1024" viewBox="0 0 1024 1024"/\1width="620" height="475" viewBox="195 150 620 475"/' \
  "$logo" >"$mark"
if ! grep -q 'viewBox="195 150 620 475"' "$mark"; then
  echo "$logo: expected a 1024 x 1024 SVG (viewBox \"0 0 1024 1024\")" >&2
  exit 1
fi

for client in $clients; do
  jq --arg c "$client" '{client_id: $c} + .' "$here/branding/theme.json" |
    curl -fsS -X PUT -H "$auth" -H 'Content-Type: application/json' --data-binary @- "$base/theme/$client" >/dev/null
  for kind in logo favicon; do
    curl -fsS -X PUT -H "$auth" -F "file=@$mark;type=image/svg+xml" "$base/clients/$client/$kind" >/dev/null
  done
  echo "client $client: theme, logo and favicon applied"
done
