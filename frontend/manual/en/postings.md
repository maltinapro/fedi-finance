---
title: Posting, journal and posting rules
description: How to post in FediFinance, what the journal shows and how posting rules suggest accounts – reviewed, traceable and unalterable.
slug: postings
counterpart: postings
order: 3
updated: 2026-12-29
legal: true
review: true
---

This chapter explains how you post on the **Journal** tab under **Accounting** and how the **rules** that suggest accounts work. Each section starts with a short explanation in plain words; the details and the legal basis follow (HGB = German Commercial Code, AO = Fiscal Code, EStG = Income Tax Act, UStG = VAT Act).

## The journal {#journal}

> **In plain words:** The journal is the book in which all entries stand one after another. Each gets a consecutive number and stays as it is forever.

**In detail.** The journal shows the entries of a fiscal year, newest first: number, booking date, voucher number, text and business partner, all lines with debit and credit, and the total amount. If a rule matched when posting, it says whether the entry follows the rule or deviates from it.

Numbers start at 1 in each fiscal year and have no gaps. Before the first entry the company data (More, Company) must be set up, because fiscal year and currency come from there. Reading needs the permission to read accounting; posting needs the permission to post (roles owner and accountant).

**Legal basis:** § 238 (1) HGB (a knowledgeable third party must be able to follow the transactions), § 239 (2) HGB and § 146 (1) AO (complete, correct, timely, orderly).

## Field: Fiscal year and period {#fiscal-year}

> **In plain words:** A fiscal year is twelve months that need not start on 1 January. Each of its months is a period. Here you choose which time range the journal shows.

**In detail.**

- The start of the fiscal year is part of the company data. A fiscal year is named after the calendar year in which it starts: if it starts in April, 31 March 2026 belongs to fiscal year 2025, period 12.
- Period 1 is the first month of the fiscal year, period 12 the last.
- FediFinance derives year and period from the booking date.
- After the first entry, the start of the fiscal year and the currency cannot be changed; otherwise old entries would fall into other periods or have another currency.

**Legal basis:** § 240 (2) HGB (a fiscal year has at most twelve months), § 4a EStG (profit determination by fiscal year).

## Field: Booking date {#booking-date}

> **In plain words:** The day the transaction is booked for, usually the date on the voucher or bank statement. It decides the year and month of the entry.

**In detail.** Today is filled in. Post promptly; cash receipts and payments must be recorded daily. FediFinance also stores who posted when.

**Legal basis:** § 146 (1) AO (timely; cash daily), § 252 (1) no. 5 HGB (expenses and income belong to the year in which they arise).

## Field: Voucher number {#voucher-number}

> **In plain words:** The number of the paper or file that proves what happened, for example the supplier's invoice number. No entry without a voucher.

**In detail.** Required, at most 64 characters. An auditor finds the voucher of an entry by this number. Keep the voucher itself; filing it in FediFinance comes with the document archive.

**Legal basis:** § 238 (1) HGB, § 257 HGB and § 147 AO (retention of vouchers), GoBD (voucher principle).

## Field: Business partner {#counterparty}

> **In plain words:** Who paid or was paid, for example “Telekom Deutschland GmbH”. Optional, but it helps the rules suggest the right accounts.

**In detail.** Free text, at most 200 characters. Enter only what the entry needs (data minimisation, Art. 5 (1) (c) GDPR).

**Legal basis:** § 239 (2) HGB (complete and correct records).

## Field: Booking text {#booking-text}

> **In plain words:** A short sentence on what it was, for example “Mobile phone March”. It should still be understandable in ten years.

**In detail.** Required, at most 200 characters. The rules compare the words of the text and business partner; numbers, month names, legal forms and filler words do not count.

**Legal basis:** § 238 (1) HGB (traceable for knowledgeable third parties).

## Posting lines: debit equals credit {#balanced-entries}

> **In plain words:** Each entry has at least two lines, one debit and one credit. Both sides must add up to the same amount, otherwise you cannot post.

**In detail.** **Add line** posts several accounts in one entry (at most 100 lines); **Remove** takes a surplus line out again, even while errors are shown. Example (SKR 03): office supplies of €119 paid from the bank account:

| Account              | Side   | Amount |
| -------------------- | ------ | ------ |
| 4930 Office supplies | Debit  | 100.00 |
| 1576 Input VAT 19 %  | Debit  | 19.00  |
| 1200 Bank            | Credit | 119.00 |

Below the lines you see debit, credit and the difference as you type. An account cannot be on both sides. FediFinance does not calculate VAT yet; you enter the tax line. The database itself also checks that debit equals credit.

**Legal basis:** § 242 (3) HGB (annual accounts of balance sheet and profit and loss), § 239 (2) HGB (correct records), § 15 UStG (input tax deduction).

## Field: Account of a line {#posting-account}

> **In plain words:** The drawer this amount belongs to.

**In detail.** Click into the field and type the start of the number or part of the name, for example “4210” or “miete” (the SKR charts have German names); several words narrow the search further (“vorsteuer 19”). Choose the account with the mouse or with the arrow keys and Enter. A search without a choice empties the field, so that no wrong account is posted. All active accounts of the chart are offered (see [Chart of accounts](topic:chart-of-accounts)). If one is missing, create it first.

**Legal basis:** § 238 (1) HGB, § 145 (1) AO (overview for knowledgeable third parties).

## Field: Debit or credit {#posting-side}

> **In plain words:** Debit is the left, credit the right side of an account. For expenses, the expense account is debited and the bank account credited.

**In detail.** Whether an account grows on the debit or credit side depends on its type (see [Double-entry bookkeeping](topic:double-entry)).

**Legal basis:** § 238 (1) HGB (principles of proper bookkeeping).

## Field: Amount {#posting-amount}

> **In plain words:** How much money this line concerns, always as a positive number. Debit and credit say whether it is added or taken away.

**In detail.** Greater than zero, at most two decimal places, in the currency of the company. FediFinance calculates exactly in cents, not with rounded floating point numbers. Foreign currencies are not supported yet.

**Legal basis:** § 244 HGB (annual accounts in euro), § 239 (2) HGB.

## Correcting mistakes {#corrections}

> **In plain words:** Posted entries are never overwritten or deleted. If something was wrong, you post it back and then post it correctly.

**In detail.** A posted entry can neither be changed nor deleted; the database prevents it as well. To correct it, post the same accounts with swapped sides (reversal), refer to the original voucher, and then post the correct entry. A dedicated reversal function follows. The change log records every entry.

**Legal basis:** § 146 (4) AO and § 239 (3) HGB (the original content must remain visible), GoBD.

## Posting rules {#posting-rules}

> **In plain words:** A rule says: “If it mentions Telekom, then telephone costs to bank.” When posting, FediFinance suggests the accounts; you decide and post.

**In detail.** The rule engine works strictly by the book: the same input and rules always give the same result. It uses only **active** rules, written by a person or approved. It never posts by itself. If several rules match, the longest pattern wins, then a match on the business partner, then a manual rule over a learned one.

Each entry records which rule matched and whether it was posted as suggested; the list shows this as “followed” and “deviated”. Rules are never deleted but **switched off**, so old entries stay traceable. All steps are in the change log. FediFinance ships no fixed tax rules as long as they are not reviewed for tax.

**Legal basis:** § 145 (1) AO (traceability), GoBD (procedural documentation: rules and their approval are documented).

## Suggestions from your entries {#learned-rules}

> **In plain words:** FediFinance remembers how you post, especially when you deviate from a rule. If you post something the same way several times, it proposes a new rule. It applies only after you approve it.

**In detail.** A simple statistical model counts words and word groups (up to three words) of business partner and booking text. It proposes a rule when at least **three** entries with a pattern have the same accounts and these are at least **80 %** of all entries with it. For entries with several lines, the debit and credit account with the largest amount count. The proposal shows this evidence (“3 of 3 entries”).

- **Approve:** the rule becomes active. It replaces an active rule with the same pattern, which is switched off.
- **Reject:** the same combination is not proposed again.

If there is already a rule for the pattern, only entries since its approval count. The model runs on your server; no data goes to external services.

**Legal basis:** § 146 (1) AO and § 239 (2) HGB: the person posting stays responsible; suggestions never take effect without approval.

## Field: Pattern of a rule {#rule-pattern}

> **In plain words:** The words by which the rule recognises an entry, for example “Telekom”.

**In detail.** One to five words that appear in this order in the business partner or text. Case, punctuation, numbers, month names, legal forms and filler words do not count. There is at most one active rule per pattern.

**Legal basis:** § 145 (1) AO (traceable rules).

## Field: Accounts of a rule {#rule-accounts}

> **In plain words:** The two accounts the rule suggests: one for debit, one for credit.

**In detail.** Two different active accounts; you search for them as for the [account of a line](topic:posting-account). A rule does not add VAT lines.

**Legal basis:** § 238 (1) HGB (proper bookkeeping).

## Legal basis at a glance {#postings-legal}

> **In plain words:** The provisions this chapter relies on. This classification has not yet been reviewed by a tax advisor (#45).

| Provision | Content (paraphrased)                                         |
| --------- | ------------------------------------------------------------- |
| § 238 HGB | Duty to keep books; traceable for knowledgeable third parties |
| § 239 HGB | Complete, correct, timely, orderly, unaltered books           |
| § 240 HGB | Inventory; fiscal year of at most twelve months               |
| § 257 HGB | Retention of documents                                        |
| § 145 AO  | General requirements for bookkeeping and records              |
| § 146 AO  | Rules of order: timely, orderly, unalterable                  |
| § 147 AO  | Retention of documents                                        |
| § 4a EStG | Profit determination period (fiscal year)                     |
| § 15 UStG | Input tax deduction                                           |
