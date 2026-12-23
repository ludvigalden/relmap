#!/bin/sh
# A project's pnpm, whose Vitest reports as Vitest 5 does: JUnit into the
# file --outputFile names, else into the package. VITEST=broken is a
# Vitest that ends before its report, VITEST=elsewhere one whose
# configuration puts the report in a file of its own (it exits with
# VITEST_EXIT), VITEST=absent a
# project without one.
if [ "${1-}" = --version ]; then
    echo 10.28.0
    exit 0
fi
[ "${1-} ${2-}" = "exec vitest" ] || exit 0
if [ "${VITEST-}" = absent ]; then
    echo ' ERR_PNPM_RECURSIVE_EXEC_FIRST_FAIL  Command "vitest" not found'
    exit 254
fi
if [ "${VITEST-}" = broken ]; then
    echo 'failed to load config' >&2
    exit 1
fi
if [ "${VITEST-}" = elsewhere ]; then
    echo "JUNIT report written to reports/junit.xml"
    exit "${VITEST_EXIT:-0}"
fi
out=.vitest/junit/output.xml
for arg; do
    case $arg in --outputFile=*) out=${arg#*=} ;; esac
done
mkdir -p "$(dirname "$out")"
cat > "$out" << 'XML'
<?xml version="1.0" encoding="UTF-8" ?>
<testsuites name="vitest tests" tests="2" failures="1" errors="0" time="0.01">
    <testsuite name="src/index.test.ts" timestamp="2026-12-23T00:00:00.000Z" hostname="host" tests="2" failures="1" errors="0" skipped="0" time="0.01">
        <testcase classname="src/index.test.ts" name="adds" time="0.001">
        </testcase>
        <testcase classname="src/index.test.ts" name="fails" time="0.006">
            <failure message="expected 4 to be 5" type="AssertionError">
AssertionError: expected 4 to be 5
            </failure>
        </testcase>
    </testsuite>
</testsuites>
XML
echo '<testsuites><testsuite><testcase name="printed by a test"/></testsuite></testsuites>'
echo "JUNIT report written to $out"
exit 1
