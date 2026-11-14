# What the build output set hides, inside the tracked set, and that it
# hides no tracked file.
for path in src/build/main.o src/out/app src/tmp/scratch.txt src/app.min.js src/local.sqlite src/lib.so src/notes.bak1; do
    if git check-ignore -q --no-index "$path"; then echo "ignored $path"; else echo "FAIL kept $path"; fi
done
for path in src/main.rs src/build.rs src/output.txt; do
    if git check-ignore -q --no-index "$path"; then echo "FAIL ignored $path"; else echo "kept $path"; fi
done
tracked=$(git ls-files -ci --exclude-standard)
[ -z "$tracked" ] && echo "no tracked file ignored" || echo "FAIL tracked ignored: $tracked"
