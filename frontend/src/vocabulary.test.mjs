// Checks the open vocabulary specification (E05-02, docs/vocabulary.md): the JSON schemas are valid, the examples
// validate, invalid documents are rejected, and the JSON-LD context defines every term the schemas use.
import { readFileSync, readdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import Ajv2020 from 'ajv/dist/2020.js'
import addFormats from 'ajv-formats'
import { describe, expect, it } from 'vitest'

const root = fileURLToPath(new URL('../../docs/ns/v1/', import.meta.url))
const read = (path) => JSON.parse(readFileSync(root + path, 'utf8'))
const schemaFiles = readdirSync(root + 'schema').filter((name) => name.endsWith('.schema.json'))
const exampleFiles = readdirSync(root + 'examples').filter((name) => name.endsWith('.json'))

const ajv = new Ajv2020({ strict: true, strictRequired: false, allErrors: true })
addFormats(ajv)
for (const name of schemaFiles) ajv.addSchema(read('schema/' + name))
const schemaId = (name) => `https://fedifinance.org/ns/v1/schema/${name}.schema.json`
const validator = (name) => ajv.getSchema(schemaId(name))

const valid = (name, document) => validator(name)(document)

// Which schema an example is validated against.
const exampleSchema = {
  'company.json': 'company',
  'invoice.json': 'invoice',
  'invoice-status.json': 'invoice-status',
  'create-invoice.json': 'activity',
  'update-company.json': 'activity',
  'follow.json': 'activity',
  'accept-follow.json': 'activity',
  'undo-follow.json': 'activity',
}

describe('schemas', () => {
  it('are valid draft 2020-12 schemas with the id of their path', () => {
    expect(schemaFiles.sort()).toEqual([
      'activity.schema.json',
      'common.schema.json',
      'company.schema.json',
      'invoice-status.schema.json',
      'invoice.schema.json',
    ])
    for (const name of schemaFiles) {
      const schema = read('schema/' + name)
      expect(schema.$id).toBe(schemaId(name.replace('.schema.json', '')))
      expect(ajv.validateSchema(schema), name).toBe(true)
    }
  })
})

describe('examples', () => {
  it('are all assigned to a schema', () => {
    expect(exampleFiles.sort()).toEqual(Object.keys(exampleSchema).sort())
  })

  for (const [file, schema] of Object.entries(exampleSchema)) {
    it(`${file} validates against ${schema}`, () => {
      const validate = validator(schema)
      expect(validate(read('examples/' + file)), JSON.stringify(validate.errors)).toBe(true)
    })
  }

  it('invoice totals add up', () => {
    const cents = (amount) => Math.round(Number(amount) * 100)
    for (const invoice of [
      read('examples/invoice.json'),
      read('examples/create-invoice.json').object,
    ]) {
      const net = invoice.lines.reduce((sum, line) => sum + cents(line.netAmount), 0)
      expect(cents(invoice.netTotal)).toBe(net)
      expect(cents(invoice.netTotal) + cents(invoice.taxTotal)).toBe(cents(invoice.grossTotal))
      for (const line of invoice.lines) {
        expect(cents(line.netAmount)).toBe(
          Math.round(Number(line.quantity) * cents(line.unitPrice)),
        )
      }
      if (invoice.taxBreakdown) {
        const tax = invoice.taxBreakdown.reduce((sum, row) => sum + cents(row.taxAmount), 0)
        expect(tax).toBe(cents(invoice.taxTotal))
      }
    }
  })
})

describe('invalid documents', () => {
  const invoice = () => read('examples/invoice.json')

  it('reject a foreign or missing context', () => {
    for (const context of [
      'https://fedifinance.org/ns/v1',
      ['https://fedifinance.org/ns/v1', 'https://www.w3.org/ns/activitystreams'],
      [
        'https://www.w3.org/ns/activitystreams',
        'https://fedifinance.org/ns/v1',
        'https://evil.example/ctx',
      ],
      ['https://www.w3.org/ns/activitystreams', 'https://fedifinance.org/ns/v2'],
    ]) {
      expect(valid('invoice', { ...invoice(), '@context': context })).toBe(false)
    }
  })

  it('reject an invoice without lines, attachment or PDF', () => {
    expect(valid('invoice', { ...invoice(), lines: [] })).toBe(false)
    expect(valid('invoice', { ...invoice(), attachment: [] })).toBe(false)
    const xmlOnly = invoice()
    xmlOnly.attachment = xmlOnly.attachment.filter((a) => a.role === 'xml')
    expect(valid('invoice', xmlOnly)).toBe(false)
  })

  it('reject an invoice without a delivery date or period', () => {
    const document = invoice()
    delete document.deliveryStart
    delete document.deliveryEnd
    expect(valid('invoice', document)).toBe(false)
    expect(valid('invoice', { ...document, deliveryDate: '2026-11-30' })).toBe(true)
  })

  it('reject amounts that are not decimal strings and more than one recipient', () => {
    expect(valid('invoice', { ...invoice(), netTotal: 1100 })).toBe(false)
    expect(valid('invoice', { ...invoice(), netTotal: '1,100.00' })).toBe(false)
    expect(valid('invoice', { ...invoice(), grossTotal: '1297.0000000' })).toBe(false)
    expect(
      valid('invoice', {
        ...invoice(),
        to: ['https://a.example/actor', 'https://b.example/actor'],
      }),
    ).toBe(false)
  })

  it('reject unknown VAT cases, schemes and malformed identifiers', () => {
    const document = invoice()
    document.lines[0].taxCategory = 'zero'
    expect(valid('invoice', document)).toBe(false)
    expect(valid('invoice', { ...invoice(), vatScheme: 'other' })).toBe(false)
    const badIban = invoice()
    badIban.paymentAccount.iban = 'de89 3704 0044 0532 0130 00'
    expect(valid('invoice', badIban)).toBe(false)
    expect(valid('invoice', { ...invoice(), attributedTo: 'acme.example' })).toBe(false)
  })

  it('reject an attachment without checksum', () => {
    const document = invoice()
    delete document.attachment[0].sha256
    expect(valid('invoice', document)).toBe(false)
  })

  it('require the explanation or payment date of a status', () => {
    const status = read('examples/invoice-status.json')
    const withStatus = (fields) => ({ ...status, ...fields })
    const noPaymentDate = withStatus({})
    delete noPaymentDate.paymentDate
    expect(valid('invoice-status', noPaymentDate)).toBe(false)
    expect(valid('invoice-status', withStatus({ status: 'rejected' }))).toBe(false)
    expect(valid('invoice-status', withStatus({ status: 'rejected', reason: 'Wrong buyer' }))).toBe(
      true,
    )
    expect(valid('invoice-status', withStatus({ status: 'received' }))).toBe(true)
    expect(valid('invoice-status', withStatus({ status: 'refunded' }))).toBe(false)
  })

  it('require name, legal form and version of a company', () => {
    for (const field of ['name', 'legalForm', 'version']) {
      const company = read('examples/company.json')
      delete company[field]
      expect(valid('company', company), field).toBe(false)
    }
    expect(valid('company', { ...read('examples/company.json'), legalForm: 'corporation' })).toBe(
      false,
    )
  })

  it('accept only Create for documents and Update for companies in an activity', () => {
    const create = read('examples/create-invoice.json')
    const update = read('examples/update-company.json')
    expect(valid('activity', { ...create, type: 'Update' })).toBe(false)
    expect(valid('activity', { ...update, type: 'Create' })).toBe(false)
    expect(valid('activity', { ...create, type: 'Delete' })).toBe(false)
    expect(valid('activity', { ...create, to: [] })).toBe(false)
  })

  it('accept the handshake activities only with the object that belongs to them', () => {
    const follow = read('examples/follow.json')
    const accept = read('examples/accept-follow.json')
    const undo = read('examples/undo-follow.json')
    // Follow names the partner's actor, the answers refer to a Follow (by id or embedded).
    expect(valid('activity', { ...follow, object: { id: follow.object } })).toBe(false)
    expect(valid('activity', { ...follow, object: 'not an iri' })).toBe(false)
    expect(valid('activity', { ...accept, object: { ...accept.object, type: 'Note' } })).toBe(false)
    expect(valid('activity', { ...accept, object: { type: 'Follow' } })).toBe(false)
    expect(valid('activity', { ...accept, type: 'Reject' })).toBe(true)
    expect(valid('activity', { ...accept, object: undo.object })).toBe(true)
    expect(valid('activity', { ...undo, object: 'not an iri' })).toBe(false)
    // Documents are not handshake objects, and a handshake needs an addressee.
    const create = read('examples/create-invoice.json')
    expect(valid('activity', { ...create, type: 'Follow' })).toBe(false)
    expect(valid('activity', { ...follow, type: 'Create' })).toBe(false)
    expect(valid('activity', { ...follow, to: [] })).toBe(false)
  })
})

// Terms of the ActivityStreams context that the schemas and examples use (not redefined by the FediFinance context).
const activityStreamsTerms = new Set([
  '@context',
  'id',
  'type',
  'name',
  'url',
  'to',
  'actor',
  'object',
  'published',
  'updated',
  'attributedTo',
  'attachment',
  'mediaType',
  'inbox',
  'outbox',
  'preferredUsername',
  'Organization',
  'Document',
  'Create',
  'Update',
])

describe('context', () => {
  const terms = read('context.jsonld')['@context']

  const collectKeys = (value, keys = new Set()) => {
    if (Array.isArray(value)) value.forEach((item) => collectKeys(item, keys))
    else if (value && typeof value === 'object') {
      for (const [key, nested] of Object.entries(value)) {
        keys.add(key)
        collectKeys(nested, keys)
      }
    }
    return keys
  }

  /** Property names declared in the `properties` of a schema (and nested `$defs`), without keyword names. */
  const propertyNames = (schema, names = new Set()) => {
    if (Array.isArray(schema)) schema.forEach((item) => propertyNames(item, names))
    else if (schema && typeof schema === 'object') {
      for (const [key, value] of Object.entries(schema)) {
        if (key === 'properties') Object.keys(value).forEach((name) => names.add(name))
        propertyNames(value, names)
      }
    }
    return names
  }

  it('is protected and keeps terms in the FediFinance namespace', () => {
    expect(terms['@protected']).toBe(true)
    expect(terms.ff).toBe('https://fedifinance.org/ns/v1#')
    for (const [term, definition] of Object.entries(terms)) {
      if (term.startsWith('@') || ['ff', 'xsd', 'sec'].includes(term)) continue
      const iri = typeof definition === 'string' ? definition : definition['@id']
      expect(iri, term).toMatch(/^(ff|sec):[A-Za-z0-9]+$/)
    }
  })

  it('defines every property and type that the schemas and examples use', () => {
    const used = new Set()
    for (const name of schemaFiles) propertyNames(read('schema/' + name), used)
    for (const name of exampleFiles) collectKeys(read('examples/' + name), used)
    const undefinedTerms = [...used].filter(
      (name) => !(name in terms) && !activityStreamsTerms.has(name),
    )
    expect(undefinedTerms).toEqual([])
  })

  it('does not redefine ActivityStreams terms', () => {
    for (const term of activityStreamsTerms) expect(term in terms, term).toBe(false)
  })

  it('types decimals and dates so that they are not JSON numbers or plain strings', () => {
    for (const name of [
      'netTotal',
      'taxTotal',
      'grossTotal',
      'amountDue',
      'unitPrice',
      'netAmount',
      'quantity',
    ]) {
      expect(terms[name]['@type'], name).toBe('xsd:decimal')
    }
    for (const name of ['issueDate', 'dueDate', 'deliveryDate', 'paymentDate']) {
      expect(terms[name]['@type'], name).toBe('xsd:date')
    }
    expect(terms.lines['@container']).toBe('@list')
  })
})
