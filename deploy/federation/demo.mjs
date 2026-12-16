// Demo scenario "company group" (E05-13): a holding and two subsidiaries, each running its own FediFinance instance
// (f1, f2, f3 of the federation test stack, deploy/federation), link up, exchange invoices with PDF and XML in both
// directions, confirm receipt, ask a question and report payment (`ff:InvoiceStatus`) - the core of the product
// without any foreign partner. Everything goes through the public API of the instances, like a user's client does.
//
// Start it with `make dev-demo` (starts a fresh stack, then runs this script) or, against a fresh stack, with
// `node deploy/federation/demo.mjs`. The script stops with an error (exit code 1) if a step does not work as described
// in docs/federation.md, so it doubles as a check in CI. No dependencies, only Node.js (fetch).
import assert from "node:assert/strict";

const idp = `http://127.0.0.1:${process.env.FEDERATION_IDP_PORT ?? 18090}`;

/** The group: the `domain` is what the companies call each other inside the Docker network, the `url` is the published port. */
const holding = {
  name: "Muster Holding GmbH",
  domain: "f1:8080",
  url: `http://127.0.0.1:${process.env.FEDERATION_F1_PORT ?? 18081}`,
  city: "München",
  postalCode: "80331",
  vatId: "DE811000001",
  email: "buchhaltung@holding.example",
};
const sales = {
  name: "Muster Vertrieb GmbH",
  domain: "f2:8080",
  url: `http://127.0.0.1:${process.env.FEDERATION_F2_PORT ?? 18082}`,
  city: "Hamburg",
  postalCode: "20095",
  vatId: "DE811000002",
  email: "buchhaltung@vertrieb.example",
};
const production = {
  name: "Muster Produktion GmbH",
  domain: "f3:8080",
  url: `http://127.0.0.1:${process.env.FEDERATION_F3_PORT ?? 18083}`,
  city: "Stuttgart",
  postalCode: "70173",
  vatId: "DE811000003",
  email: "buchhaltung@produktion.example",
};
const group = [holding, sales, production];

let token;

/** A request to an instance as the owner; `body` is sent as JSON. Returns the status, the parsed body and the raw bytes. */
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
  return { status: response.status, body: json, bytes };
}

/** The same, but the status has to be `expected`. */
async function ok(instance, method, path, body, expected = 200) {
  const response = await call(instance, method, path, body);
  assert.equal(response.status, expected, `${method} ${instance.url}${path}: ${response.bytes.toString("utf8")}`);
  return response.body;
}

/** Calls `check` until it returns a value (not `undefined`/`false`) or `timeoutMs` passed. */
async function eventually(what, check, timeoutMs = 30_000) {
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

const say = (text = "") => console.log(text);
const step = (number, title) => say(`\n== ${number}. ${title} ==`);

// ---------------------------------------------------------------------------------------------------------------------
// Amounts: decimal strings, calculated in integer cents (never floating point)

const cents = (amount) => {
  const [whole, fraction = ""] = amount.split(".");
  return BigInt(whole) * 100n + BigInt(fraction.padEnd(2, "0").slice(0, 2));
};
const decimal = (value) => `${value / 100n}.${String(value % 100n).padStart(2, "0")}`;
const money = (amount) => `${Number(amount).toLocaleString("de-DE", { minimumFractionDigits: 2 })} EUR`;

/** The `ff:Invoice` from `seller` to `buyer`; every line is `{ description, quantity (integer), unit, unitPrice }`, all at 19 % VAT. */
function makeInvoice(seller, buyer, number, lines) {
  const issued = new Date();
  const day = (date) => date.toISOString().slice(0, 10);
  const due = new Date(issued.getTime() + 14 * 86_400_000);
  const periodStart = new Date(Date.UTC(issued.getUTCFullYear(), issued.getUTCMonth() - 1, 1));
  const periodEnd = new Date(Date.UTC(issued.getUTCFullYear(), issued.getUTCMonth(), 0));

  let net = 0n;
  const items = lines.map((line, index) => {
    const lineNet = BigInt(line.quantity) * cents(line.unitPrice);
    net += lineNet;
    return {
      position: index + 1,
      description: line.description,
      quantity: String(line.quantity),
      unit: line.unit,
      unitPrice: line.unitPrice,
      netAmount: decimal(lineNet),
      taxCategory: "standard",
      taxRate: "19",
    };
  });
  const tax = (net * 19n + 50n) / 100n;
  return {
    seller: { id: `http://${seller.domain}/actor`, name: seller.name, legalForm: "gmbh" },
    buyer: { id: `http://${buyer.domain}/actor`, name: buyer.name },
    invoiceNumber: number,
    issueDate: day(issued),
    dueDate: day(due),
    deliveryStart: day(periodStart),
    deliveryEnd: day(periodEnd),
    currency: "EUR",
    vatScheme: "regular",
    lines: items,
    taxBreakdown: [{ taxCategory: "standard", taxRate: "19", taxableAmount: decimal(net), taxAmount: decimal(tax) }],
    netTotal: decimal(net),
    taxTotal: decimal(tax),
    grossTotal: decimal(net + tax),
    amountDue: decimal(net + tax),
  };
}

/** A small, valid one-page PDF with the given lines of text. The real PDFs come from PDFCraft (docs/pdfcraft.md), this is a stand-in. */
function makePdf(textLines) {
  const escape = (text) => text.replace(/[\\()]/g, "\\$&");
  const content = ["BT", "/F1 11 Tf", "15 TL", "56 780 Td", ...textLines.map((text) => `(${escape(text)}) Tj T*`), "ET"].join("\n");
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
    `<< /Length ${content.length} >>\nstream\n${content}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
  ];
  let file = "%PDF-1.4\n";
  const offsets = objects.map((object, index) => {
    const offset = file.length;
    file += `${index + 1} 0 obj\n${object}\nendobj\n`;
    return offset;
  });
  const xref = file.length;
  file += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  file += offsets.map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`).join("");
  file += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(file, "latin1");
}

/** A minimal machine-readable invoice (a stand-in for ZUGFeRD/XRechnung, which PDFCraft produces). */
function makeXml(invoice) {
  const escape = (text) => text.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const lines = invoice.lines
    .map((line) => `  <Line position="${line.position}" quantity="${line.quantity}" unit="${escape(line.unit)}" net="${line.netAmount}">${escape(line.description)}</Line>`)
    .join("\n");
  return Buffer.from(
    `<?xml version="1.0" encoding="UTF-8"?>\n<Invoice id="${escape(invoice.invoiceNumber)}" issued="${invoice.issueDate}" currency="${invoice.currency}">\n` +
      `  <Seller>${escape(invoice.seller.name)}</Seller>\n  <Buyer>${escape(invoice.buyer.name)}</Buyer>\n${lines}\n` +
      `  <Total net="${invoice.netTotal}" tax="${invoice.taxTotal}" gross="${invoice.grossTotal}"/>\n</Invoice>\n`,
  );
}

// ---------------------------------------------------------------------------------------------------------------------
// Steps of the scenario

const links = async (instance) => (await ok(instance, "GET", "/api/v1/federation/links")).items;
const linkTo = async (instance, partner) => (await links(instance)).find((item) => item.domain === partner.domain);
const documents = async (instance, direction) => (await ok(instance, "GET", `/api/v1/federation/documents?direction=${direction}`)).items;

function company(instance) {
  return {
    name: instance.name,
    legal_form: "gmbh",
    address: { street: "Musterstraße 1", postal_code: instance.postalCode, city: instance.city, country: "DE" },
    email: instance.email,
    phone: "+49 89 123456",
    vat_id: instance.vatId,
    tax_number: "143/815/08156",
    managing_directors: ["Erika Muster"],
    // The address is public, e-mail, VAT ID and managing directors only for linked partners; the phone number stays private
    visibility: { address: "public", email: "partner", vat_id: "partner", managing_directors: "partner" },
  };
}

const articles = {
  [holding.domain]: [{ name: "Konzernumlage Verwaltung", sku: "K-100", unit: "Monat", unit_price: "2500.00", tax_rate: "19", revenue_account: "8400" }],
  [sales.domain]: [{ name: "Vertriebsleistung Konzern", sku: "V-200", unit: "Std.", unit_price: "95.00", tax_rate: "19", revenue_account: "8400" }],
  [production.domain]: [
    { name: "Fertigungsteil A-100", sku: "P-100", unit: "Stk.", unit_price: "48.50", tax_rate: "19", revenue_account: "8400" },
    { name: "Lohnfertigung", sku: "P-200", unit: "Std.", unit_price: "72.00", tax_rate: "19", revenue_account: "8400" },
  ],
};

/** `requester` adds `partner` by its domain; `partner` accepts the link request. */
async function connect(requester, partner) {
  const added = await ok(requester, "POST", "/api/v1/partners/federated", { domain: partner.domain, customer: true, supplier: true }, 201);
  assert.equal(added.partner.source, "federated");
  assert.equal(added.partner.federation_domain, partner.domain);
  await eventually(`${partner.name} sees the request`, async () => (await linkTo(partner, requester))?.state === "received");
  assert.equal((await ok(partner, "POST", `/api/v1/federation/links/${requester.domain}/accept`)).state, "linked");
  await eventually(`${requester.name} is linked`, async () => (await linkTo(requester, partner))?.state === "linked");
  say(`  ${requester.name} -> ${partner.name}: Anfrage, Annahme, verbunden`);
}

/** `partner` also adds `requester` as business partner (the link exists, so no new request is sent). */
async function addBack(partner, requester) {
  const added = await ok(partner, "POST", "/api/v1/partners/federated", { domain: requester.domain, customer: true, supplier: true }, 201);
  assert.equal(added.link.state, "linked");
}

/** Sends an invoice with PDF and XML from `seller` to `buyer`; returns the sent document. */
async function sendInvoice(seller, buyer, number, lines) {
  const invoice = makeInvoice(seller, buyer, number, lines);
  const pdf = makePdf([
    `Rechnung ${number}`,
    `${seller.name}, ${seller.postalCode} ${seller.city}`,
    `an ${buyer.name}`,
    "",
    ...invoice.lines.map((line) => `${line.position}. ${line.description}: ${line.quantity} ${line.unit} x ${line.unitPrice} = ${line.netAmount}`),
    "",
    `Netto ${invoice.netTotal}  USt 19 % ${invoice.taxTotal}  Brutto ${invoice.grossTotal} EUR`,
    `Zahlbar bis ${invoice.dueDate}`,
  ]);
  const sent = await ok(
    seller,
    "POST",
    "/api/v1/federation/documents",
    {
      partner_domain: buyer.domain,
      invoice,
      attachments: [
        { role: "pdf", media_type: "application/pdf", name: `${number}.pdf`, content_base64: pdf.toString("base64") },
        { role: "xml", media_type: "application/xml", name: `${number}.xml`, content_base64: makeXml(invoice).toString("base64") },
      ],
    },
    201,
  );
  assert.equal(sent.state, "delivered");
  assert.equal(sent.files.length, 2);
  say(`  ${number}: ${seller.name} -> ${buyer.name}, ${money(invoice.grossTotal)} (brutto), PDF + XML`);
  return { seller, buyer, number, sent, invoice };
}

/** The draft the recipient received for an invoice that was sent. */
async function draftOf(invoice) {
  const found = await eventually(`${invoice.buyer.name} holds ${invoice.number}`, async () =>
    (await documents(invoice.buyer, "incoming")).find((item) => item.invoice_number === invoice.number),
  );
  assert.equal(found.state, "draft", "an incoming invoice is a draft until it is booked");
  assert.equal(found.partner_domain, invoice.seller.domain);
  assert.equal(found.gross_total, invoice.invoice.grossTotal);
  return found;
}

/** The recipient reports a status; waits until the issuer sees it. */
async function report(invoice, draft, status, extra = {}) {
  await ok(invoice.buyer, "POST", `/api/v1/federation/documents/${draft.id}/status`, { status, ...extra });
  await eventually(`${invoice.seller.name} sees "${status}" for ${invoice.number}`, async () =>
    (await ok(invoice.seller, "GET", `/api/v1/federation/documents/${invoice.sent.id}`)).status === status);
}

async function main() {
  say("FediFinance - Demo Unternehmensgruppe: Holding + zwei Töchter, drei Instanzen, keine fremden Partner");

  step(0, "Vorbereitung");
  for (const instance of group) {
    await eventually(`${instance.url} is ready`, async () => (await call(instance, "GET", "/ready", undefined, null)).status === 200, 120_000);
  }
  const response = await fetch(`${idp}/token?roles=owner`, { method: "POST" });
  assert.equal(response.status, 200, "the stand-in IdP hands out a token");
  token = (await response.json()).access_token;
  for (const instance of group) {
    const existing = (await links(instance)).length + (await documents(instance, "outgoing")).length;
    assert.equal(existing, 0, `${instance.name} holds data of an earlier run: start from scratch with \`make dev-federation-down\` (or use \`make dev-demo\`)`);
  }
  say("  Drei Instanzen laufen, Anmeldung über den Stand-in-IdP");

  step(1, "Stammdaten: Unternehmen und Artikel");
  for (const instance of group) {
    await ok(instance, "PUT", "/api/v1/company", company(instance));
    for (const article of articles[instance.domain]) {
      await ok(instance, "POST", "/api/v1/articles", article, 201);
    }
    const actor = await call(instance, "GET", "/actor", undefined, null);
    assert.equal(actor.status, 200);
    assert.equal(actor.body.name, instance.name);
    assert.equal(actor.body.email, undefined, "the e-mail address is not public");
    say(`  ${instance.name} (${instance.domain}): Unternehmen, ${articles[instance.domain].length} Artikel; öffentlich nur Name und Anschrift`);
  }

  step(2, "Verbinden über die Domain (Handshake): Holding <-> Töchter, Töchter untereinander");
  await connect(holding, sales);
  await connect(holding, production);
  await connect(sales, production);
  await addBack(sales, holding);
  await addBack(production, holding);
  await addBack(production, sales);
  for (const instance of group) {
    const partners = (await ok(instance, "GET", "/api/v1/partners?source=federated")).items;
    assert.equal(partners.length, 2, `${instance.name} has two federated partners`);
    say(`  ${instance.name}: Partner ${partners.map((partner) => partner.name).sort().join(", ")}`);
  }
  const released = await eventually("the holding holds the partner view of the sales company", async () => {
    const view = await call(holding, "GET", `/api/v1/federation/links/${sales.domain}/company`);
    return view.status === 200 && view.body;
  });
  assert.equal(released.email, sales.email, "the e-mail address was released to the linked partner");
  assert.equal(released.vat_id, sales.vatId, "the VAT ID was released to the linked partner");
  assert.equal(released.phone, null, "the phone number stays private");
  say(`  Abgleich: ${holding.name} kennt ${released.name} mit E-Mail und USt-IdNr. (freigegeben), die Telefonnummer bleibt privat`);

  step(3, "Gegenseitige Rechnungen (PDF + XML, signiert zugestellt)");
  const year = new Date().getUTCFullYear();
  const umlageSales = await sendInvoice(holding, sales, `RE-${year}-1001`, [{ description: "Konzernumlage Verwaltung", quantity: 1, unit: "Monat", unitPrice: "2500.00" }]);
  const umlageProduction = await sendInvoice(holding, production, `RE-${year}-1002`, [{ description: "Konzernumlage Verwaltung", quantity: 1, unit: "Monat", unitPrice: "2500.00" }]);
  const parts = await sendInvoice(production, sales, `PR-${year}-0501`, [
    { description: "Fertigungsteil A-100", quantity: 200, unit: "Stk.", unitPrice: "48.50" },
    { description: "Lohnfertigung", quantity: 16, unit: "Std.", unitPrice: "72.00" },
  ]);
  const distribution = await sendInvoice(sales, holding, `VT-${year}-0101`, [{ description: "Vertriebsleistung Konzern", quantity: 40, unit: "Std.", unitPrice: "95.00" }]);
  const sentInvoices = [umlageSales, umlageProduction, parts, distribution];

  step(4, "Empfangsbestätigung und Eingangsrechnung als Entwurf");
  const drafts = new Map();
  for (const invoice of sentInvoices) {
    const draft = await draftOf(invoice);
    drafts.set(invoice.number, draft);
    await eventually(`${invoice.seller.name} learns that ${invoice.number} arrived`, async () =>
      (await ok(invoice.seller, "GET", `/api/v1/federation/documents/${invoice.sent.id}`)).status === "received");
    say(`  ${invoice.number}: bei ${invoice.buyer.name} als Entwurf, ${invoice.seller.name} sieht "received"`);
  }

  step(5, "Prüfung, Rückfrage und Zahlungsbestätigung (ff:InvoiceStatus)");
  const paymentDate = new Date().toISOString().slice(0, 10);
  const pay = (invoice) => ({ payment_date: paymentDate, paid_amount: invoice.invoice.grossTotal, payment_reference: invoice.number });

  await report(umlageSales, drafts.get(umlageSales.number), "in_process");
  await report(umlageSales, drafts.get(umlageSales.number), "accepted");
  await report(umlageSales, drafts.get(umlageSales.number), "paid", pay(umlageSales));
  say(`  ${umlageSales.number}: in Bearbeitung -> akzeptiert -> bezahlt`);

  await report(umlageProduction, drafts.get(umlageProduction.number), "accepted");
  await report(umlageProduction, drafts.get(umlageProduction.number), "paid", pay(umlageProduction));
  say(`  ${umlageProduction.number}: akzeptiert -> bezahlt`);

  const query = await call(sales, "POST", `/api/v1/federation/documents/${drafts.get(parts.number).id}/status`, { status: "under_query" });
  assert.equal(query.status, 422, "a query needs a reason");
  await report(parts, drafts.get(parts.number), "under_query", { reason: "Bestellung nennt 180 Teile, berechnet sind 200" });
  const asked = await ok(production, "GET", `/api/v1/federation/documents/${parts.sent.id}`);
  assert.equal(asked.status_reason, "Bestellung nennt 180 Teile, berechnet sind 200");
  await report(parts, drafts.get(parts.number), "accepted");
  await report(parts, drafts.get(parts.number), "paid", pay(parts));
  say(`  ${parts.number}: Rückfrage mit Begründung -> akzeptiert -> bezahlt`);

  await report(distribution, drafts.get(distribution.number), "accepted");
  say(`  ${distribution.number}: akzeptiert, Zahlung steht noch aus`);

  step(6, "Ergebnis");
  for (const instance of group) {
    say(`\n  ${instance.name}`);
    for (const direction of ["outgoing", "incoming"]) {
      for (const item of await documents(instance, direction)) {
        const label = direction === "outgoing" ? "Ausgang" : "Eingang";
        const partner = group.find((member) => member.domain === item.partner_domain)?.name ?? item.partner_domain;
        say(`    ${label.padEnd(7)} ${item.invoice_number}  ${partner.padEnd(22)} ${money(item.gross_total).padStart(14)}  ${item.state}/${item.status}`);
      }
    }
  }
  const finalStates = Object.fromEntries(
    await Promise.all(sentInvoices.map(async (invoice) => [invoice.number, (await ok(invoice.seller, "GET", `/api/v1/federation/documents/${invoice.sent.id}`)).status])),
  );
  assert.deepEqual(finalStates, {
    [umlageSales.number]: "paid",
    [umlageProduction.number]: "paid",
    [parts.number]: "paid",
    [distribution.number]: "accepted",
  });
  const history = await ok(production, "GET", `/api/v1/federation/documents/${parts.sent.id}`);
  say(`\n  Verlauf von ${parts.number} beim Aussteller: ${history.statuses.map((status) => status.status).join(" -> ")}`);

  say("\nFertig. Die Instanzen laufen weiter; ausprobieren mit einem Token:");
  say(`  TOKEN=$(curl -s -X POST '${idp}/token?roles=owner' | jq -r .access_token)`);
  for (const instance of group) {
    say(`  curl -s -H "Authorization: Bearer $TOKEN" ${instance.url}/api/v1/federation/documents | jq   # ${instance.name}`);
  }
  say("Zurücksetzen und Stoppen: make dev-federation-down");
}

main().catch((error) => {
  console.error(`\nDemo fehlgeschlagen: ${error instanceof Error ? error.message : error}`);
  process.exit(1);
});
