# Every tool record of the four verbs that write the relmap-tools/1
# stream carries exactly the fields of the contract, whatever its state;
# and a reader that knows only `type`, `name` and `state` reads them.
set -u
{
    relmap tools doctor --json
    relmap tools install --json
    relmap tools list --json
    relmap tools path --json
    relmap tools path --json hosty
} > all.jsonl 2> all.err
fields="type name used pin pin_source state version provenance key bins installed size seconds cause detail notes inputs hints outside_runs repository"
bad=0
tools=0
while IFS= read -r line; do
    case $line in
        *'"type":"tool"'*) ;;
        *) continue ;;
    esac
    tools=$((tools + 1))
    for field in $fields; do
        case $line in
            *"\"$field\":"*) ;;
            *)
                echo "no $field: $line"
                bad=1
                ;;
        esac
    done
    count=$(printf '%s\n' "$line" | sed -e 's/"bins":\[[^]]*\]/"bins":0/' -e 's/"inputs":{[^}]*}/"inputs":0/' | grep -o '"[a-z_]*":' | wc -l)
    if [ "$count" -ne 20 ]; then
        echo "$count fields: $line"
        bad=1
    fi
done < all.jsonl
if [ $bad -eq 0 ]; then echo "$tools tool records, each with exactly the 20 fields"; fi
echo "headers: $(grep -c '^{"type":"header","schema":"relmap-tools/1"' all.jsonl)"
sed -n 's/.*"type":"tool","name":"\([^"]*\)".*"state":"\([^"]*\)".*/\1 \2/p' all.jsonl | sort -u
