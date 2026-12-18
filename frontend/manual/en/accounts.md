---
title: Accounts and chart of accounts
description: Why a company needs accounts, how the chart of accounts (SKR 03, SKR 04) is built and what to enter in the fields.
slug: accounts
counterpart: accounts
order: 2
updated: 2026-12-18
legal: true
review: true
---

This chapter explains why a business needs accounts, how the chart of accounts in FediFinance is built, and what to enter in the fields under **Accounting**. Every section starts with a short explanation in plain words, followed by the technical details and the legal basis. The section numbers refer to German law (HGB = Commercial Code, AO = Fiscal Code).

## Why do you need accounts? {#why-accounts}

> **In plain words:** An account is a drawer for similar money movements: one for the bank balance, one for office supplies, one for your sales revenue. If every payment goes into the right drawer, at the end of the year you can see where the money came from, where it went and what is left.

**In detail.** Anyone who runs a commercial business must keep books and make business transactions and the state of their assets visible in them. The bookkeeping must be organised so that a knowledgeable third party (for example the tax office or an auditor) can get an overview within a reasonable time. That only works if every transaction is assigned to a ledger account. At the end, the balances of the accounts produce the balance sheet and the profit and loss statement (P&L), as well as the VAT return.

Without accounts you would only have a list of payments. With accounts you can answer the questions that management, banks and the tax office ask: How much money is in the bank? What do customers owe us? How much did we spend on rent? How much VAT do we have to pay?

**Legal basis:**

- § 238 (1) HGB: duty to keep books; a knowledgeable third party must be able to get an overview.
- § 145 (1) AO: the same requirement for tax purposes.
- § 140 AO: anyone who must keep books under other laws also meets this duty for tax.
- § 141 AO: duty to keep books for commercial businesses above certain size thresholds.

## Double-entry bookkeeping: debit and credit {#double-entry}

> **In plain words:** Every entry always touches two accounts, and both sides are equal. When a customer pays an invoice, the bank account grows and at the same time what the customer still owes shrinks. That way every mistake shows up, because the totals no longer balance.

**In detail.** An entry names one account on the **debit** side (left) and one account on the **credit** side (right) with the same amount. Whether an account increases on the debit or the credit side depends on its account type (see [Account types](topic:account-types)):

| Account type               | Increases on | Normal balance |
| -------------------------- | ------------ | -------------- |
| Asset, expense             | Debit        | Debit          |
| Liability, equity, revenue | Credit       | Credit         |

**Example (SKR 03).** A customer pays an invoice of €1,190 (€1,000 revenue and €190 VAT). For the invoice you debit _Receivables from goods and services_ (1400) with €1,190 against _Revenue 19 % VAT_ (8400) credited with €1,000 and _VAT 19 %_ (1776) credited with €190. For the payment you debit _Bank_ (1200) against _Receivables from goods and services_ (1400) credited, each with €1,190.

FediFinance will post entries from the next development step (E06-02). For now this chapter only describes the chart of accounts itself.

**Legal basis:**

- § 239 (2) HGB and § 146 (1) AO: entries must be complete, correct, timely and orderly.
- § 246 (1) HGB: the annual financial statements must contain all assets, liabilities, expenses and revenue.

## Chart of accounts and account frameworks (SKR 03, SKR 04) {#chart-of-accounts}

> **In plain words:** The chart of accounts is the table of contents of your books: the list of all drawers with number and name. So that you do not start from scratch, there are ready-made templates, the standard account frameworks SKR 03 and SKR 04. Tax advisors and accounting programs all know them.

**In detail.** An **account framework** (Kontenrahmen) is a general template with number ranges (account classes); the **chart of accounts** (Kontenplan) is the selection a single business uses from it. In Germany the DATEV standard frameworks are widespread:

- **SKR 03** is organised by the flow in the business (process structure). Classes include: 0 fixed assets and capital, 1 financial and private accounts, 3 goods received, 4 operating expenses, 8 revenue, 9 carry-forward and statistical accounts.
- **SKR 04** follows the layout of the annual financial statements. Classes include: 0 fixed assets, 1 current assets, 2 equity, 3 liabilities, 4 operating revenue, 6 operating expenses, 9 carry-forward and statistical accounts.

The files shipped with FediFinance are an **excerpt** of the accounts a small business needs day to day, not the full framework. You create further accounts yourself (see [Account number](topic:account-number)). A tax advisor has not yet reviewed the assignment of the accounts.

**Legal basis:** The law does not prescribe a particular framework. It requires orderly, traceable bookkeeping (§ 238 (1) HGB, § 145 (1) AO). The structure of the balance sheet and the P&L is set by § 266 and § 275 HGB; the chart of accounts must make that statement possible.

## Account types {#account-types}

> **In plain words:** The account type says _what_ an account represents: something you own, something you owe, equity, income or expenses. It determines where the account appears in the annual statements.

**In detail.** FediFinance knows six account types:

### Asset {#type-asset}

> **In plain words:** What the business owns or is owed: bank balance, cash, machinery, open customer invoices, deductible input VAT.

Shown on the assets side of the balance sheet (§ 266 (2) HGB). Increases on the debit side.

### Liability {#type-liability}

> **In plain words:** What the business owes others: bank loans, open supplier invoices, VAT that goes to the tax office, provisions.

Shown on the liabilities side of the balance sheet under liabilities and provisions (§ 266 (3) HGB). Increases on the credit side.

### Equity {#type-equity}

> **In plain words:** The part of the assets that belongs to the owners: paid-in capital, reserves and, for sole proprietors, private withdrawals and contributions.

Shown on the liabilities side of the balance sheet (§ 266 (3) letter A HGB). Increases on the credit side.

### Revenue {#type-revenue}

> **In plain words:** Money the business earns: sales revenue, interest, other income.

Shown in the profit and loss statement (§ 275 HGB). Increases on the credit side.

### Expense {#type-expense}

> **In plain words:** Money the business spends to operate: rent, salaries, office supplies, goods purchased, depreciation.

Shown in the profit and loss statement (§ 275 HGB). Increases on the debit side.

### Statistical {#type-statistical}

> **In plain words:** An auxiliary account for figures that appear in no balance sheet, for example balances carried forward from the previous year. It is neither income nor expense.

Statistical accounts (class 9) are part of neither the balance sheet nor the P&L.

You can change the account type later as long as nothing has been posted to the account. Once entries exist (from E06-02), FediFinance will block the change.

## Field: Account number {#account-number}

> **In plain words:** The number is the account's name for computers and tax advisors, for example 1200 for the bank. It is unique and cannot be changed after creation, so that old entries always point to the same account.

**In detail.**

- 4 to 8 digits. Leading zeros count: `0400` is not `400`.
- A number is used only once. If it already exists, FediFinance reports a conflict.
- Choose your own accounts in the number range of the matching account class (see [Chart of accounts](topic:chart-of-accounts)) and leave gaps so that accounts can be added in between later.
- After saving, the number is fixed. If you want a different one, create a new account and deactivate the old one (see [Status](topic:account-status)).

**Legal basis:** § 239 (2) HGB, § 146 (1) AO (orderly, traceable records); § 146 (4) AO (an entry may not be changed so that its original content can no longer be determined). A changed number afterwards would do exactly that.

## Field: Name {#account-name}

> **In plain words:** The name says in a few words what belongs in the account, for example "Office supplies" or "Revenue 19 % VAT". It is there for people who read the books.

**In detail.**

- Required, 1 to 200 characters.
- The name may change; the number stays the same.
- Choose a name your tax advisor will understand too. For accounts with a tax rate, put the rate in the name (for example "Input VAT 19 %").

**Legal basis:** § 145 (1) AO and § 238 (1) HGB: the books must be understandable to a knowledgeable third party; clear account names help with that.

## Field: Account type {#account-type}

> **In plain words:** Here you choose whether the account represents something owned, something owed, equity, income or an expense. The choice determines which part of the balance sheet or P&L the account ends up in.

**In detail.** Required. The six possible values are listed in the section [Account types](topic:account-types). For accounts from a standard framework the type is already set correctly. For your own accounts it follows the account class of the number: a class 4 number in SKR 03 is an expense account, a class 8 number a revenue account.

**Legal basis:** § 266 and § 275 HGB (structure of the balance sheet and the P&L).

## Field: Chart of accounts {#account-chart}

> **In plain words:** Here you choose the template (SKR 03 or SKR 04) from which FediFinance takes the standard accounts. If you leave the field empty, FediFinance uses the template stored in the company data.

**In detail.**

- SKR 03 and SKR 04 are available. If none is chosen, the framework from the company's **tax profile** applies (More, Company). If none is set there either, FediFinance asks you to choose.
- You can use only **one** framework. If accounts of the other framework already exist, FediFinance rejects the import, because the same numbers mean different things in SKR 03 and SKR 04 (1200 is the bank in SKR 03 and the receivables in SKR 04).
- Accounts that already exist stay unchanged by the import.

Which framework you take is usually decided by your tax advisor. If you are starting out and plan to hand the books over later, ask there first.

**Legal basis:** No statute prescribes SKR 03 or SKR 04 (see [Chart of accounts](topic:chart-of-accounts)); orderly bookkeeping is required (§ 238 (1) HGB, § 145 AO).

## Field: Account is active (status) {#account-status}

> **In plain words:** An account is never deleted, only hidden. When you no longer need an account, set it to "inactive". Old entries stay readable.

**In detail.**

- Active accounts appear in selection lists and in the chart of accounts. Show inactive accounts with **Show inactive**.
- Deactivating and activating can be reversed at any time.
- Single accounts cannot be deleted, and that is on purpose (see [Immutability](topic:accounts-immutability)).

**Legal basis:** § 146 (4) AO and § 239 (3) HGB: entries and records may not be changed so that their original content can no longer be determined. A deleted account would take away the assignment of entries. § 257 HGB and § 147 AO: retention duty for books and records.

## Importing accounts {#accounts-import}

> **In plain words:** Instead of creating every account by hand, you take over the standard accounts of SKR 03 or SKR 04 with one click. You can safely repeat the import: what is already there stays, only missing accounts are added. Imported the wrong chart? See [Resetting the chart of accounts](topic:accounts-reset).

**In detail.** On the **Accounting** page, the **Import chart of accounts** button starts the import.

1. Choose the framework or leave the field empty (then the tax profile applies, see [Chart of accounts](topic:account-chart)).
2. Confirm with **Import**.
3. FediFinance reports how many accounts are new and how many already existed ("104 new, 0 already present").

Accounts that already exist, even ones you renamed, are **not** overwritten. The import is a single transaction: either all missing accounts are added or none. The import is recorded in the change log.

If you do not have the permission to post, you see the chart of accounts read-only and cannot import.

**Legal basis:** § 239 (2) HGB and § 146 (1) AO (complete, correct, timely and orderly records); § 146 (4) AO supports the traceability of the change.

## Resetting the chart of accounts {#accounts-reset}

> **In plain words:** Did you import the wrong chart by mistake, for example SKR 04 instead of SKR 03? As long as you have not posted anything, you delete the whole chart of accounts with one click and import the right one. Once something has been posted, this is no longer possible.

**In detail.** On the **Accounting** page, the **Reset chart of accounts** button opens a confirmation that states how many accounts will be deleted.

1. Check the number and confirm with **Delete all accounts**.
2. FediFinance deletes all accounts, including self-created and inactive ones, in a single transaction.
3. Then import the chart you want (see [Importing accounts](topic:accounts-import)).

Converting from SKR 03 to SKR 04 by automatically mapping the accounts is deliberately not offered: the two frameworks cannot be compared account by account (for example, bank and revenue accounts are in different number ranges), so a mapping would be error-prone. If nothing has been posted yet, you do not need it.

As soon as entries exist on accounts, FediFinance refuses the reset (notice "accounts already have postings"); accounts can then only be deactivated (see [Immutability](topic:accounts-immutability)). The reset is recorded in the change log (number and affected charts). It requires the permission to post.

**Legal basis:** § 146 (4) AO and § 239 (3) HGB (no changes that hide the original): before the first posting there is no record that would be changed; afterwards accounts are kept. § 257 HGB and § 147 AO (retention). This classification has not yet been reviewed by a tax advisor (#45).

## Immutability and deletion (GoBD) {#accounts-immutability}

> **In plain words:** Bookkeeping is like a diary in ink: you may add and correct, but not erase without a trace. That is why FediFinance does not delete accounts and does not change the number.

**In detail.** The principles for the proper keeping and retention of books in electronic form (GoBD) require that entries and their master data are traceable and unalterable. In FediFinance, for accounts:

- Accounts are not deleted, only deactivated. The only exception: as long as nothing has been posted, the whole chart can be reset (see [Resetting the chart of accounts](topic:accounts-reset)).
- Number and origin (standard framework or self-created) are fixed after creation.
- Name, type and status can be changed. Changes appear in the change log.
- Mistakes in entries are corrected later with reversal entries, not by overwriting.

**Legal basis:** § 146 (4) AO, § 239 (3) HGB, GoBD (BMF letter on the principles for the proper keeping and retention of books, records and documents in electronic form).

## Legal basis at a glance {#accounts-legal}

> **In plain words:** An overview of the provisions this chapter relies on, so that you can look them up.

| Provision | Content (paraphrased)                                                                               |
| --------- | --------------------------------------------------------------------------------------------------- |
| § 238 HGB | Duty to keep books; traceable for a knowledgeable third party                                       |
| § 239 HGB | Keeping the commercial books: complete, correct, timely, orderly; no changes that hide the original |
| § 246 HGB | Completeness of the annual financial statements                                                     |
| § 257 HGB | Retention of documents                                                                              |
| § 266 HGB | Structure of the balance sheet                                                                      |
| § 275 HGB | Structure of the profit and loss statement                                                          |
| § 140 AO  | Bookkeeping duties under other laws also apply for tax                                              |
| § 141 AO  | Duty to keep books for certain taxpayers                                                            |
| § 145 AO  | General requirements for bookkeeping and records                                                    |
| § 146 AO  | Rules of order: timely, orderly, unalterable                                                        |
| § 147 AO  | Rules of order for retaining documents                                                              |
