//! What a release's annotated tag commits to: the identity of its
//! version file, the sha256 of every file of the release, and the OCI
//! manifest digest of every image file (`relmap.tag`).

use std::collections::BTreeMap;

/// A tag message, read block by block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commitment {
    /// The first line: the identity of the version file.
    pub identity: String,
    /// Block 2: each file of the release, by name, with its sha256.
    pub sums: BTreeMap<String, String>,
    /// Block 3: each `*.oci.tar` file, by name, with its manifest
    /// digest (`sha256:HEX`).
    pub oci: BTreeMap<String, String>,
}

/// Read a tag message: the identity line, then the `HEX  FILE` lines
/// of block 2 and the `oci sha256:HEX  FILE` lines of block 3. A line
/// of neither shape is left out, so a tag minted before block 3 reads
/// with no OCI digest and a tag of the identity alone with no file.
pub fn read(message: &str) -> Commitment {
    let mut lines = message.lines().map(str::trim_end);
    let identity = lines
        .by_ref()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned();
    let mut found = Commitment {
        identity,
        ..Commitment::default()
    };
    for line in lines {
        if let Some(rest) = line.strip_prefix("oci ") {
            if let Some((digest, file)) = rest.split_once("  ")
                && let Some(hex) = digest.strip_prefix("sha256:")
                && is_hex64(hex)
                && !file.is_empty()
            {
                found.oci.insert(file.to_owned(), digest.to_owned());
            }
        } else if let Some((sum, file)) = line.split_once("  ")
            && is_hex64(sum)
            && !file.is_empty()
        {
            found.sums.insert(file.to_owned(), sum.to_owned());
        }
    }
    found
}

fn is_hex64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
