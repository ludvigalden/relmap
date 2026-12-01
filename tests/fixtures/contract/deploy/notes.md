Paginated ledger listings

Ledger listings return a cursor instead of the full set; clients follow the next
cursor.

## Breaking

- Ledger listings are paginated

## Migration

- Clients must follow the next cursor.
