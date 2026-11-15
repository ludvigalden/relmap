//! What a suite-bound action is handed and what it hands back: the
//! placeholders of its command line. The suites themselves, their
//! cases and the selection belong to the test layer.

/// The placeholders a suite-bound action's arguments may name:
/// `{cases}` is one argument per unit handed over, `{cases.file}` the
/// selection file in the task's scratch, `{records.file}` the file a
/// protocol-speaking engine writes its records to, and `{cases.order}`
/// the order asked of an engine that honours one.
pub const PLACEHOLDERS: &[&str] = &["cases", "cases.file", "records.file", "cases.order"];

/// The selection file's name in a task's scratch directory.
pub const CASES_FILE: &str = "cases.in";

/// The records file's name in a task's scratch directory.
pub const RECORDS_FILE: &str = "records.out";
