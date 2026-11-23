#!/bin/sh
# TKT-1 in a comment.
echo "TKT-2 # in a string" # TKT-1 after a string
echo ${#TKT} TKT-2 'TKT-2 # quoted'
cat <<EOT
# TKT-2 in a here-document
EOT
echo done # TKT-1 after the here-document
