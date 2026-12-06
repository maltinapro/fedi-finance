#!/usr/bin/env bash
# Test of the external-IdP login (E02-06): logs in to realm "dev" through the brokered IdP "company-sso"
# (realm "partner-idp" of the same Keycloak) with the Authorization Code flow + PKCE, as a browser would,
# and checks that the group mapper grants the role and that the API accepts the token.
#
# Uses the host name localhost (the redirect URIs of the dev realms are registered for it).
# Needs `make dev` (Keycloak, Postgres) and `make run` (API on :8080); requires curl, jq and openssl.
set -euo pipefail

kc="http://localhost:${KEYCLOAK_PORT:-8081}"
api="http://127.0.0.1:${API_PORT:-8080}"
realm="${kc}/realms/dev"
redirect="http://localhost:5173/"
password="dev-password-1234"
jar="$(mktemp)"
page="$(mktemp)"
trap 'rm -f "$jar" "$page"' EXIT

fail() { echo "FAIL: $*" >&2; exit 1; }

# Logs in as <username> at the IdP and prints the roles reported by GET /api/v1/me.
login() {
  local username=$1 verifier challenge url action location code token
  : >"$jar"
  verifier="$(openssl rand -hex 32)"
  challenge="$(printf %s "$verifier" | openssl dgst -sha256 -binary | openssl base64 -A | tr '+/' '-_' | tr -d '=')"
  url="${realm}/protocol/openid-connect/auth?client_id=fedifinance-app&response_type=code&scope=openid"
  url+="&redirect_uri=${redirect}&code_challenge=${challenge}&code_challenge_method=S256&kc_idp_hint=company-sso"

  # 1. realm "dev" redirects to the login page of the IdP (cookies keep the session)
  curl -fsSL -c "$jar" -b "$jar" -o "$page" "$url" || fail "authorization request"
  action="$(grep -o 'action="[^"]*"' "$page" | head -1 | sed 's/^action="//; s/"$//; s/&amp;/\&/g')"
  [ -n "$action" ] || fail "no login form of the IdP (is the realm partner-idp imported?)"
  case "$action" in *realms/partner-idp/*) ;; *) fail "login form is not the IdP's: $action" ;; esac

  # 2. the user signs in at the IdP; Keycloak redirects back through the broker to the app's redirect URI
  location="$(curl -sS -c "$jar" -b "$jar" -o /dev/null -w '%{redirect_url}' \
    --data-urlencode "username=${username}" --data-urlencode "password=${password}" "$action")"
  for _ in 1 2 3 4 5; do
    case "$location" in "${redirect}"*) break ;; esac
    [ -n "$location" ] || fail "login at the IdP failed (no redirect)"
    location="$(curl -sS -c "$jar" -b "$jar" -o "$page" -w '%{redirect_url}' "$location")"
  done
  case "$location" in "${redirect}"*) ;; *) fail "did not end at the app redirect URI: ${location}" ;; esac
  code="$(printf %s "$location" | sed -n 's/.*[?&]code=\([^&]*\).*/\1/p')"
  [ -n "$code" ] || fail "no authorization code in ${location}"

  # 3. the app exchanges the code (PKCE)
  token="$(curl -fsS "${realm}/protocol/openid-connect/token" \
    -d grant_type=authorization_code -d client_id=fedifinance-app -d "code=${code}" \
    -d "redirect_uri=${redirect}" -d "code_verifier=${verifier}" | jq -r .access_token)"
  [ -n "$token" ] && [ "$token" != null ] || fail "token exchange"

  # 4. the API validates the token and reports identity + roles
  curl -fsS -H "$(printf '%s: %s %s' Authorization Bearer "$token")" "${api}/api/v1/me" | jq -c '{subject, roles, permissions: (.permissions | length)}'
}

echo "partner.finance (group finance -> role accountant):"
me="$(login partner.finance)"
echo "  $me"
[ "$(printf %s "$me" | jq -r '.roles | join(",")')" = accountant ] || fail "expected exactly the role accountant"

echo "partner.other (group marketing -> no role):"
me="$(login partner.other)"
echo "  $me"
[ "$(printf %s "$me" | jq -r '.roles | length')" = 0 ] || fail "expected no roles"

echo "OK: external IdP login works and the group mapper assigns the role"

