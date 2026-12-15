#!/bin/sh
# Prints the routing table as session context. awk escapes it as one JSON string.
cat >/dev/null
awk 'BEGIN { ORS = ""; printf "{\"additionalContext\":\"" }
{ sub(/\r$/, ""); gsub(/\\/, "\\\\"); gsub(/"/, "\\\""); gsub(/\t/, "\\t"); print $0 "\\n" }
END { print "\"}\n" }' "$(dirname "$0")/routing.md"
