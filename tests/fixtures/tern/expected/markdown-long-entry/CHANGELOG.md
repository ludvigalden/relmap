# Changelog

## 1.0.0 (2026-10-05)

Daily digest emails

The first notify release sends each workspace a daily digest of ledger activity,
grouped by account and sorted by the time each entry was posted to the ledger.

### Added

- Daily digest emails, rendered from the templates in
  `services/notify/templates/digest.html.tmpl` and sent once a day at the
  workspace's local send hour
- Delivery follows
  <https://docs.example.com/notify/digest/delivery-schedule-and-retry-policy-for-every-workspace-locale>
- Render a digest by hand with `notify digest render --workspace acme --locale
sv-SE --since yesterday --format html`
- Check every template before a release with `notify digest check --workspace
acme --locale sv-SE --since yesterday --until today --format html --templates
services/notify/templates --strict` and fix what it reports
- Set
  `NOTIFY_DIGEST_TEMPLATE_DIRECTORY_OVERRIDE_FOR_LOCAL_DEVELOPMENT_AND_TESTING=1`
  to use local templates
