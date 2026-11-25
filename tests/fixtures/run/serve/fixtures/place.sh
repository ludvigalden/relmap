#!/bin/sh
# Writes each carried library of libraries/ with the composed tree's
# path in its download addresses: a carried library names its downloads
# as written, so the case's own path is put in before it is passed.
for template in libraries/*.kdl.in; do
    sed "s#@TREE@#$1#g" "$template" > "${template%.in}"
done
