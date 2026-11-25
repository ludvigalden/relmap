#!/bin/sh
# Writes dist/prog: a program whose release carries the library
# libraries/browsers.kdl of the composed tree $1, and prints it when
# asked, as a program embeds the library it was built with.
cat > dist/prog <<PROG
#!/bin/sh
case "\$1" in
    relmap-library) exec cat "$1/libraries/browsers.kdl" ;;
    --version) echo "prog 0.3.0" ;;
esac
PROG
