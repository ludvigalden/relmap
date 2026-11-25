# Writes .env.local with the token and a value of 600 KB beside it: the
# many forms of so long a value are more than the redaction expression
# can be built from.
set -eu
blob=$(yes 'a1b2c3d4e5f6g7h8i9j0' | head -c 600000 | tr -d '\n')
printf 'DEMO_API_TOKEN=d0tenv-t0ken-value-123456\nDEMO_BLOB=%s\n' "$blob" > .env.local
