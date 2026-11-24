# Writes the committed commits block of the bounded-identity cases: the
# current author and committer, and an old address and an old committer
# name allowed up to the bound alone. The first argument is the bound: a
# revision, written as the full hash of the commit it names, or as given
# when it names none or when a second argument says as-written.
if [ "$2" != as-written ] && full=$(git rev-parse --verify --quiet "$1^{commit}"); then
    bound=$full
else
    bound=$1
fi
mkdir -p map
cat >map/commits.kdl <<KDL
// Who may author and commit: the current address and name always, the
// old ones for the commits the bound reaches.
repo demo {
    commits {
        author {
            email "fixture@example.invalid"
        }
        author until="$bound" {
            email "old@example.invalid"
        }
        committer "A Fixture"
        committer "Elder" until="$bound"
    }
}
KDL
