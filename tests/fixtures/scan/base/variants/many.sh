# One hundred commits after the first, each adding a line.
i=1
while [ "$i" -le 100 ]; do
    echo "$i" >> src/b.txt
    git commit -q -am "chore: step $i"
    i=$((i + 1))
done
