#!/bin/sh
# Writes the first map as a shell does: the redirect makes the file
# before relmap reads the map directory.
mkdir -p map && relmap map suggest > map/repo.kdl
