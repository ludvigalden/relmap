//! Places the trees a `kdlith.lock` pins in kdlith's store: reads the
//! lock, names the paths, digests, fetches and renames into place, by
//! kdlith's store contract and none of its code.

mod digest;
mod git;
mod key;
mod lock;
mod place;

pub use digest::{NoDigest, hex, tree_digest};
pub use git::{Cache, GitError};
pub use key::{is_commit, is_digest, normalize_path, origin_key, target};
pub use lock::{LockError, LockedSource, read_lock};
pub use place::{
    Item, Options, Placement, Refusal, Standing, Status, Verified, place_source, sweep,
    verify_source,
};
