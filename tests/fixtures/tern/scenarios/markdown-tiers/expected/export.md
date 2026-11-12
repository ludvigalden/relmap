# Changelog

## api

### 2.7.0 (2026-10-05)

Batched ledger writes

The API accepts ledger writes in batches of up to 500 entries. Migration 0007
adds the batches table and applies before the new code.

#### Added

- Batched ledger writes

## es-runtime

### 1.2.0 (2026-10-10)

Streaming results and safer retries

Results stream from tern as it produces them, and the runtime no longer retries
after a non-transient exit.

#### Added

- Stream results as tern produces them

#### Fixed

- No retries after a non-transient exit

## go-sdk

### 0.9.0 (2026-10-07)

Retries with backoff in ledgerclient

ledgerclient retries idempotent calls with exponential backoff, so transient API
errors no longer surface to callers.

#### Fixed

- Idempotent calls retry with backoff

## notify

### 1.13.0-rc.1 (2026-11-05)

_Prerelease on the rc channel._

SMS alerts (candidate)

A candidate for 1.13.0: alerts can be sent by SMS to the numbers a workspace
lists.

#### Added

- SMS alerts

### 1.12.0 (2026-11-04)

Console links

Each digest entry links to its ledger in the console.

#### Added

- Digest entries link to the console

### 1.11.0 (2026-11-03)

Signed webhooks

Webhook payloads carry a signature made with the workspace secret, so receivers
can verify them.

#### Added

- Signed webhook payloads

### 1.10.0 (2026-11-02)

Webhook alerts

- Webhook delivery for alerts

### 1.4.1 (2026-11-01)

Slack retry fix for 1.4

- Slack posts retry after a rate limit

### 1.9.0 (2026-10-31)

Localised dates

- Localised digest dates

### 1.8.0 (2026-10-30)

Alerts in the digest

- Digests list the day's alerts

### 1.7.0 (2026-10-29)

Threshold alerts

- Threshold alerts

### 1.6.0 (2026-10-28)

Quiet hours

- Quiet hours for alerts

### 1.5.0 (2026-10-27)

HTML digests

- HTML digest emails

### 1.4.0 (2026-10-26)

Slack delivery

- Digests can post to Slack

### Older releases

- 1.3.0 (2026-10-25): One-click unsubscribe
- 1.2.0 (2026-10-23): Weekly digests
- 1.1.0 (2026-10-22): Digests in local time
- 1.0.0 (2026-10-05): Daily digest emails

## site-docs

### 1.5.0 (2026-10-07)

New pricing page

The docs site adds a pricing page.

#### Documentation

- Pricing page

## tern

### 0.4.0-rc.2 (2026-10-18)

_Prerelease on the rc channel._

CSV escaping fix on top of rc.1

Second release candidate for 0.4.0. It carries everything in rc.1 and fixes
quoting of commas and newlines in CSV report output.

#### Added

- Install tern from npm with @tern/cli

#### Fixed

- CSV reports quote commas and newlines
- Ledger totals round half-even

### 0.3.0 (2026-10-02)

PDF reports and multi-currency ledgers

tern reports can be exported as PDF, and ledgers hold amounts in several
currencies, converted through embedded rate tables.

#### Added

- Export reports as PDF
- Ledgers hold amounts in several currencies

#### Migration

- Existing ledgers default to the currency in tern.toml.
