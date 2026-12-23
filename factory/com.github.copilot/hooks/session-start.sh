#!/bin/sh
# Prints the routing table as session context, escaped as one JSON string. It uses only shell
# builtins, cat, and dirname, because Azure Linux images have no awk.
cat >/dev/null
table=$(dirname "$0")/routing.md
# Fails before writing a response when the table cannot be read.
cat "$table" >/dev/null || exit
tab=$(printf '\t')
cr=$(printf '\r')
# Replaces each $1 in $line with $2.
replace() {
    rest=$line
    line=
    while :; do
        case $rest in
            *"$1"*)
                line=$line${rest%%"$1"*}$2
                rest=${rest#*"$1"}
                ;;
            *) break ;;
        esac
    done
    line=$line$rest
}
printf '%s' '{"additionalContext":"'
while IFS= read -r line || [ -n "$line" ]; do
    line=${line%"$cr"}
    replace '\' '\\'
    replace '"' '\"'
    replace "$tab" '\t'
    printf '%s\\n' "$line"
done <"$table"
printf '"}\n'
