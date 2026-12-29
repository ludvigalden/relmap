# A name two tools provide runs the first of them while both are at one
# version, from the kept answer the second time; once the other is
# replaced by another version the name is refused, and runs again when
# they agree again.
set -u
cp variants/same.kdl map/same.kdl
mkdir a b
cp tools/hosty a/duo
cp tools/hosty b/duo
chmod +x a/duo b/duo
DUO_A=$PWD/a/duo
DUO_B=$PWD/b/duo
export DUO_A DUO_B
count() { wc -l < probes.log | tr -d ' '; }
relmap tools exec duo -- first
relmap tools exec duo -- second
echo "probes of the two: $(count)"
sed 's/hosty 1.0/hosty 2.0.0/' tools/hosty > b/duo.new
chmod +x b/duo.new
mv b/duo.new b/duo
relmap tools exec duo -- third 2>&1
echo "b at 2.0.0: exit $?"
sed 's/hosty 1.0/hosty 2.0.0/; s/hosty ran/a two ran/' tools/hosty > a/duo.new
chmod +x a/duo.new
mv a/duo.new a/duo
relmap tools exec duo -- fourth
relmap tools exec demo.duo-b -- fifth
