# Ends a deploy that holds a key file with SIGTERM, then says whether
# the file outlived the run and what was released.
relmap run demo.slow-deploy >run.out 2>&1 &
pid=$!
while [ ! -e started.marker ]; do sleep 0.05; done
kill -TERM "$pid"
wait "$pid"
echo "exit=$?"
path=$(cat key-path.txt)
if [ -z "$path" ]; then echo "no key path"; elif [ -e "$path" ]; then echo "key kept"; else echo "key removed"; fi
cat release.log
