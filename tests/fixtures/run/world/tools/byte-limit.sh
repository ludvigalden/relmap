# Many files with long names, planned under a small stack limit: the
# argument space relmap sizes its batches by is the platform's least.
long=$(printf 'x%.0s' $(seq 1 200))
mkdir -p many
for i in $(seq 1 400); do echo GOOD > "many/$i-$long.txt"; done
ulimit -s 512
exec relmap plan check --only demo.notes --json
