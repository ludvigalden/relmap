# Keeps the scratch directory, then looks for the key: neither its file
# nor its value may be left anywhere.
relmap run --keep-scratch demo.keyed >run.out 2>&1
echo "exit=$?"
path=$(cat key-path.txt)
if [ -z "$path" ]; then echo "no key path"; elif [ -e "$path" ]; then echo "key kept"; else echo "key removed"; fi
if grep -rq k3y-materia1 "$TMPDIR" run.out; then echo "key in scratch"; else echo "scratch clean"; fi
grep -q "scratch kept at" run.out && echo "scratch was kept"
