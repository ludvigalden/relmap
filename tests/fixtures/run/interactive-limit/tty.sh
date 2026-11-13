# Runs `relmap run ACTION` on a pseudo-terminal, as a person would at
# one, and exits with relmap's exit status.
script -qec "relmap run $1" /dev/null
