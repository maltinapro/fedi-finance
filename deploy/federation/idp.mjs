// Stand-in identity provider of the federation test stack (deploy/federation, E05-12): serves the JWKS the API
// instances verify their tokens with and hands out signed access tokens for the roles a test asks for.
// The key pair is generated on every start. It has NO authentication and exists only inside that stack
// (published on 127.0.0.1 only); the real login is Rauthy (docs/identity.md), never use this anywhere else.
import { createServer } from "node:http";
import { createPrivateKey, generateKeyPairSync, sign } from "node:crypto";

const port = Number(process.env.PORT ?? 8090);
const issuer = process.env.ISSUER ?? "http://localhost:8090/auth/v1";
const audience = process.env.AUDIENCE ?? "fedifinance-api";
const subject = "00000000-0000-4000-8000-00000000000a";
const kid = "federation-test";

const { publicKey, privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const jwks = { keys: [{ ...publicKey.export({ format: "jwk" }), kid, alg: "ES256", use: "sig" }] };
const signer = createPrivateKey(privateKey.export({ format: "pem", type: "pkcs8" }));

const base64url = (value) => Buffer.from(value).toString("base64url");

function token(roles) {
  const now = Math.floor(Date.now() / 1000);
  const header = base64url(JSON.stringify({ alg: "ES256", typ: "JWT", kid }));
  const claims = base64url(
    JSON.stringify({
      iss: issuer,
      aud: [audience],
      sub: subject,
      typ: "Bearer",
      iat: now,
      exp: now + 3600,
      preferred_username: "federation-test",
      roles,
    }),
  );
  const signature = sign("sha256", Buffer.from(`${header}.${claims}`), {
    key: signer,
    dsaEncoding: "ieee-p1363",
  });
  return `${header}.${claims}.${base64url(signature)}`;
}

function reply(response, status, body) {
  response.writeHead(status, { "content-type": "application/json" });
  response.end(JSON.stringify(body));
}

createServer((request, response) => {
  const url = new URL(request.url ?? "/", "http://idp");
  if (request.method === "GET" && url.pathname === "/jwks") {
    reply(response, 200, jwks);
  } else if (request.method === "GET" && url.pathname === "/health") {
    reply(response, 200, { status: "ok" });
  } else if (request.method === "POST" && url.pathname === "/token") {
    // `?roles=owner,accountant`
    const roles = (url.searchParams.get("roles") ?? "").split(",").filter(Boolean);
    reply(response, 200, { access_token: token(roles), token_type: "Bearer", expires_in: 3600 });
  } else {
    reply(response, 404, { error: "not found" });
  }
}).listen(port, "0.0.0.0", () => console.log(`idp stand-in listening on ${port}`));
