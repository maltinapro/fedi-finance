// End-to-end test of the federation test environment (E05-12): three real instances (f1, f2, f3, deploy/federation)
// find each other, link up, sync master data and exchange invoices over ActivityPub, as the API of a user drives
// it. Run it against a started stack with `make dev-check-federation` (or `node --test deploy/federation/e2e.test.mjs`).
//
// The tests build on each other and run in the order of this file. No dependencies, only Node.js (fetch, node:test).
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { after, before, describe, it } from "node:test";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const idp = `http://127.0.0.1:${process.env.FEDERATION_IDP_PORT ?? 18090}`;

/** The instances: the `domain` is what partners call them, the `url` is the published port for this test. */
const instances = {
  f1: { name: "F1 Holding GmbH", domain: "f1:8080", url: `http://127.0.0.1:${process.env.FEDERATION_F1_PORT ?? 18081}` },
  f2: { name: "F2 Vertrieb GmbH", domain: "f2:8080", url: `http://127.0.0.1:${process.env.FEDERATION_F2_PORT ?? 18082}` },
  f3: { name: "F3 Produktion GmbH", domain: "f3:8080", url: `http://127.0.0.1:${process.env.FEDERATION_F3_PORT ?? 18083}` },
};
const { f1, f2, f3 } = instances;

const PDF = Buffer.from("%PDF-1.7 the legally binding invoice");
const XML = Buffer.from('<?xml version="1.0"?><Invoice/>');

let token;

/** A request to an instance as the owner (`auth` null: without a token); `body` is sent as JSON. Returns the status, the parsed body and the raw bytes. */
async function call(instance, method, path, body, auth = token) {
  const headers = {};
  if (auth) headers.authorization = ["Bearer", auth].join(" ");
  if (body !== undefined) headers["content-type"] = "application/json";
  const response = await fetch(`${instance.url}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const bytes = Buffer.from(await response.arrayBuffer());
  let json = null;
  try {
    json = JSON.parse(bytes.toString("utf8"));
  } catch {
    // binary or empty body
  }
  return { status: response.status, body: json, bytes, headers: response.headers };
}

/** The same, but the status has to be `expected`. */
async function ok(instance, method, path, body, expected = 200) {
  const response = await call(instance, method, path, body);
  assert.equal(response.status, expected, `${method} ${instance.url}${path}: ${response.bytes.toString("utf8")}`);
  return response.body;
}

/** Calls `check` until it returns a value (not `undefined`/`false`) or `timeoutMs` passed. */
async function eventually(what, check, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  let last;
  while (Date.now() < deadline) {
    try {
      last = await check();
      if (last) return last;
    } catch (error) {
      last = error;
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  assert.fail(`${what}: not reached in ${timeoutMs} ms (last: ${last instanceof Error ? last.message : JSON.stringify(last)})`);
}

/** `docker compose` of this stack, for the outage test. */
function compose(...args) {
  const file = fileURLToPath(new URL("compose.yaml", import.meta.url));
  execFileSync("docker", ["compose", "-f", file, "--project-directory", here, ...args], { stdio: "inherit" });
}

function company(instance, email) {
  return {
    name: instance.name,
    legal_form: "gmbh",
    address: { street: "Hauptstr. 1", postal_code: "80331", city: "München", country: "DE" },
    email,
    phone: "+49 89 123456",
    vat_id: "DE123456789",
    tax_number: "143/815/08156",
    managing_directors: ["Erika Muster"],
    // The address is public, e-mail, VAT ID and managing directors only for linked partners
    visibility: { address: "public", email: "partner", vat_id: "partner", managing_directors: "partner" },
  };
}

function invoice(seller, buyer, number) {
  return {
    seller: { id: `http://${seller.domain}/actor`, name: seller.name, legalForm: "gmbh" },
    buyer: { id: `http://${buyer.domain}/actor`, name: buyer.name },
    invoiceNumber: number,
    issueDate: "2026-12-15",
    dueDate: "2026-12-29",
    deliveryStart: "2026-11-01",
    deliveryEnd: "2026-11-30",
    currency: "EUR",
    vatScheme: "regular",
    lines: [
      {
        position: 1,
        description: "Beratung",
        quantity: "10",
        unit: "h",
        unitPrice: "100.00",
        netAmount: "1000.00",
        taxCategory: "standard",
        taxRate: "19",
      },
    ],
    taxBreakdown: [{ taxCategory: "standard", taxRate: "19", taxableAmount: "1000.00", taxAmount: "190.00" }],
    netTotal: "1000.00",
    taxTotal: "190.00",
    grossTotal: "1190.00",
    amountDue: "1190.00",
  };
}

/** Sends an invoice with PDF and XML from `seller` to `buyer`; returns the response. */
function send(seller, buyer, number) {
  return call(seller, "POST", "/api/v1/federation/documents", {
    partner_domain: buyer.domain,
    invoice: invoice(seller, buyer, number),
    attachments: [
      { role: "pdf", media_type: "application/pdf", name: `${number}.pdf`, content_base64: PDF.toString("base64") },
      { role: "xml", media_type: "application/xml", name: `${number}.xml`, content_base64: XML.toString("base64") },
    ],
  });
}

const documents = async (instance, direction) =>
  (await ok(instance, "GET", `/api/v1/federation/documents?direction=${direction}`)).items;

const link = async (instance, partner) =>
  (await ok(instance, "GET", "/api/v1/federation/links")).items.find((item) => item.domain === partner.domain);

describe("federation test environment", () => {
  before(async () => {
    for (const instance of Object.values(instances)) {
      await eventually(`${instance.url} is ready`, async () => (await call(instance, "GET", "/ready", undefined, null)).status === 200, 120_000);
    }
    const response = await fetch(`${idp}/token?roles=owner`, { method: "POST" });
    assert.equal(response.status, 200, "the stand-in IdP hands out a token");
    token = (await response.json()).access_token;
  });

  it("protects the API and the inbox", async () => {
    for (const instance of Object.values(instances)) {
      assert.equal((await call(instance, "GET", "/api/v1/federation/links", undefined, null)).status, 401);
    }
    // An activity without a signature is not accepted, whatever it says
    const forged = await call(f2, "POST", "/inbox", { type: "Create", actor: `http://${f1.domain}/actor` }, null);
    assert.ok(forged.status >= 400 && forged.status < 500, `forged activity: ${forged.status}`);
  });

  it("publishes the discovery documents with the public view of the company", async () => {
    for (const [index, instance] of Object.values(instances).entries()) {
      await ok(instance, "PUT", "/api/v1/company", company(instance, `info${index + 1}@example.com`));

      const actor = await call(instance, "GET", "/actor", undefined, null);
      assert.equal(actor.status, 200);
      assert.equal(actor.body.id, `http://${instance.domain}/actor`);
      assert.equal(actor.body.name, instance.name);
      assert.ok(actor.body.publicKey, "the actor carries the signing key");
      for (const hidden of ["email", "vatId", "managingDirectors", "phone", "taxNumber"]) {
        assert.equal(actor.body[hidden], undefined, `${hidden} is not public`);
      }

      const acct = encodeURIComponent(`acct:${instance.domain}@${instance.domain}`);
      const webfinger = await call(instance, "GET", `/.well-known/webfinger?resource=${acct}`, undefined, null);
      assert.equal(webfinger.status, 200);
      assert.equal(webfinger.body.subject, `acct:${instance.domain}@${instance.domain}`);

      const nodeinfo = await call(instance, "GET", "/.well-known/nodeinfo", undefined, null);
      assert.equal(nodeinfo.status, 200);
      assert.equal((await call(instance, "GET", "/nodeinfo/2.1", undefined, null)).status, 200);
    }
  });

  it("links f1 with f2 and f2 with f3 (request, acceptance) and syncs the partner view", async () => {
    const requested = await ok(f1, "POST", "/api/v1/federation/links", { domain: f2.domain }, 201);
    assert.equal(requested.state, "requested");
    await eventually("f2 sees the request", async () => (await link(f2, f1))?.state === "received");
    assert.equal((await ok(f2, "POST", `/api/v1/federation/links/${f1.domain}/accept`)).state, "linked");
    await eventually("f1 is linked", async () => (await link(f1, f2))?.state === "linked");

    await ok(f2, "POST", "/api/v1/federation/links", { domain: f3.domain }, 201);
    await eventually("f3 sees the request", async () => (await link(f3, f2))?.state === "received");
    await ok(f3, "POST", `/api/v1/federation/links/${f2.domain}/accept`);
    await eventually("f2 is linked with f3", async () => (await link(f2, f3))?.state === "linked");

    // Both sides fetched the partner view of the other one when the link was made
    const seen = await eventually("f1 holds the company of f2", async () => {
      const response = await call(f1, "GET", `/api/v1/federation/links/${f2.domain}/company`);
      return response.status === 200 && response.body;
    });
    assert.equal(seen.name, f2.name);
    assert.equal(seen.email, "info2@example.com");
    assert.equal(seen.vat_id, "DE123456789");
    assert.equal(seen.phone, null, "what is not released stays private");
    await eventually("f2 holds the company of f1", async () => (await call(f2, "GET", `/api/v1/federation/links/${f1.domain}/company`)).status === 200);
  });

  it("lets f3 refuse f1, and sends nothing to partners that are not linked", async () => {
    await ok(f1, "POST", "/api/v1/federation/links", { domain: f3.domain }, 201);
    await eventually("f3 sees the request", async () => (await link(f3, f1))?.state === "received");
    await ok(f3, "POST", `/api/v1/federation/links/${f1.domain}/reject`);
    await eventually("f1 learns about the refusal", async () => (await link(f1, f3))?.state === "rejected");

    const refused = await send(f1, f3, "RE-2026-0001");
    assert.ok(refused.status >= 400 && refused.status < 500, `invoice to a partner that is not linked: ${refused.status}`);
    assert.deepEqual(await documents(f3, "incoming"), []);
  });

  it("delivers an invoice with PDF and XML as a draft and reports the payment back", async () => {
    const sent = await send(f1, f2, "RE-2026-0042");
    assert.equal(sent.status, 201, sent.bytes.toString("utf8"));
    assert.equal(sent.body.state, "delivered");
    assert.equal(sent.body.gross_total, "1190.00");
    assert.equal(sent.body.files.length, 2);

    // The recipient holds a draft with both files, byte for byte as sent
    const [draft] = (await documents(f2, "incoming")).filter((item) => item.invoice_number === "RE-2026-0042");
    assert.equal(draft.state, "draft");
    assert.equal(draft.partner_domain, f1.domain);
    assert.equal(draft.object_id, sent.body.object_id);
    for (const [position, expected] of [[0, PDF], [1, XML]]) {
      const file = await call(f2, "GET", `/api/v1/federation/documents/${draft.id}/files/${position}`);
      assert.equal(file.status, 200);
      assert.equal(createHash("sha256").update(file.bytes).digest("hex"), createHash("sha256").update(expected).digest("hex"));
    }

    // The issuer learned that the invoice arrived; the recipient reports on, the issuer follows
    await eventually("f1 sees `received`", async () => (await ok(f1, "GET", `/api/v1/federation/documents/${sent.body.id}`)).status === "received");
    const query = await call(f2, "POST", `/api/v1/federation/documents/${draft.id}/status`, { status: "under_query" });
    assert.equal(query.status, 422, "a query needs a reason");
    await ok(f2, "POST", `/api/v1/federation/documents/${draft.id}/status`, { status: "under_query", reason: "Which order?" });
    const asked = await eventually("f1 sees the query", async () => {
      const document = await ok(f1, "GET", `/api/v1/federation/documents/${sent.body.id}`);
      return document.status === "under_query" && document;
    });
    assert.equal(asked.status_reason, "Which order?");
    await ok(f2, "POST", `/api/v1/federation/documents/${draft.id}/status`, {
      status: "paid",
      payment_date: "2026-12-20",
      paid_amount: "1190.00",
      payment_reference: "RE-2026-0042",
    });
    const paid = await eventually("f1 sees the payment", async () => {
      const document = await ok(f1, "GET", `/api/v1/federation/documents/${sent.body.id}`);
      return document.status === "paid" && document;
    });
    assert.equal(paid.statuses.length, 3);
  });

  it("delivers an invoice along the second link (f2 to f3) and keeps it from third parties", async () => {
    const sent = await send(f2, f3, "RE-2026-0100");
    assert.equal(sent.status, 201, sent.bytes.toString("utf8"));
    assert.equal((await documents(f3, "incoming")).length, 1);
    assert.equal((await documents(f1, "incoming")).length, 0, "f1 is not the addressee");
    assert.equal((await documents(f1, "outgoing")).length, 1);
  });

  it("syncs a change of the company to linked partners only", async () => {
    await ok(f1, "PUT", "/api/v1/company", { ...company(f1, "neu@example.com"), name: "F1 Holding AG & Co. KG" });
    const updated = await eventually("f2 receives the update", async () => {
      const response = await call(f2, "GET", `/api/v1/federation/links/${f1.domain}/company`);
      return response.body?.version === 2 && response.body;
    });
    assert.equal(updated.name, "F1 Holding AG & Co. KG");
    assert.equal(updated.email, "neu@example.com");
    assert.equal((await call(f3, "GET", `/api/v1/federation/links/${f1.domain}/company`)).status, 404, "f3 is not linked with f1");
  });

  it("queues an invoice while the recipient is down and delivers it when it is back", { timeout: 240_000 }, async (t) => {
    if (process.env.FEDERATION_SKIP_OUTAGE) return t.skip("FEDERATION_SKIP_OUTAGE is set");
    compose("stop", "f2");
    try {
      const sent = await send(f1, f2, "RE-2026-0200");
      assert.equal(sent.status, 202, sent.bytes.toString("utf8"));
      assert.equal(sent.body.state, "pending");
      const queue = await ok(f1, "GET", "/api/v1/federation/deliveries");
      assert.equal(queue.counts.queued, 1);
      assert.equal(queue.items[0].partner_domain, f2.domain);

      compose("start", "f2");
      await eventually("f2 is ready", async () => (await call(f2, "GET", "/ready", undefined, null)).status === 200, 120_000);
      await eventually(
        "the queued invoice is delivered",
        async () => (await ok(f1, "GET", `/api/v1/federation/documents/${sent.body.id}`)).state === "delivered",
        150_000,
      );
      const incoming = await documents(f2, "incoming");
      assert.ok(incoming.some((item) => item.invoice_number === "RE-2026-0200" && item.state === "draft"));
    } finally {
      compose("start", "f2");
    }
  });
});
