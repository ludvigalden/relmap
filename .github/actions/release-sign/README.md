# release-sign

A composite action that signs one release of the reusable
[relmap workflow](../../workflows/README.md): the workflow's `sign` job
runs it between `build` and `publish` where the caller names
`sign-environment`. Who installs the release can then tell that its
files came from a run that could use that environment's key.

It writes two files into `out`, which become assets of the release like
any other:

```text
relmap-release-manifest 1
repo OWNER/REPO
tag vX.Y.Z
<sha256>  <file>
...
```

`release-manifest.sig` is the Ed25519 signature of those bytes. To
check it, with the public key as base64 DER:

```bash
openssl base64 -d -A <<<"$PUBLIC_KEY" >key.der
```

```bash
openssl pkeyutl -verify -pubin -keyform DER -inkey key.der -rawin -in release-manifest -sigfile release-manifest.sig
```

A reader checks the signature, then that the `repo` and `tag` lines are
the ones it asked for, then each file against its line.

`sums` holds the SHA256SUMS the build jobs wrote, which the workflow
hands over as artifacts of the run. The files themselves come through
the Actions cache, which other runs may be able to write to, so a file
whose digest is not listed there is refused. For the same reason the
`build` job of a signed release restores no build cache.

The release must declare both files as artifacts of no platform
(`name "release-manifest"`, `name "release-manifest.sig"`); no build
writes them, and `sign.sh` refuses a build that did.

What it does not stop: code merged to the default branch is built and
signed like any other, and whoever can run a workflow that names the
environment can take the key out of it, a person who can change this
action or the ref its callers use among them.
