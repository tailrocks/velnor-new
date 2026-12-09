# OCI copier

`velnor-ci image seal` and `velnor-ci image push-oci` copy an OCI archive that the build job wrote to ghcr.io and Docker Hub without changing a byte. Every blob, child manifest and the root manifest keep their digests. Nothing in a workflow calls them yet.

## What the checks establish

- `seal` never opens a connection. It checks that the archive is a bounded OCI layout, that its runtime image is linux/amd64 and carries `--revision`, that its blobs are exactly the referenced ones with the right digests, and that BuildKit provenance and SBOM attestations are present exactly when `--attestations` is set.
- Each attestation manifest must name the runtime manifest: its `subject` carries the runtime manifest digest and a whole-number `size` equal to the runtime manifest size, and a missing or non-integer `size` is refused. Each in-toto statement must have `_type` `https://in-toto.io/Statement/v1`, a `predicateType` equal to its layer annotation and a `subject` array. Every subject entry that is present must carry the runtime manifest digest as `sha256`.
- Each provenance statement must record `org.opencontainers.image.revision` in its build arguments (`label:org.opencontainers.image.revision`), and the value must equal `--revision`. A missing or different value is refused. This binds the provenance to the source commit, not to this image: provenance copied from another build of the same commit passes, and that same-commit substitution is an accepted limit until signatures land.
- BuildKit's SPDX statement records no revision, so an SBOM cannot be bound to the commit on its own. An SBOM is accepted only when its attestation manifest also carries a provenance statement that passes the revision check. An attestation manifest with an SBOM and no passing provenance is refused.
- `push-oci` refuses any `--tag` other than `sha-<revision>`, before it reads the archive or opens a connection.

## Limits that stay

- **Provenance is only as trusted as the archive's producer.** The archive is not signed. Anyone who controls the archive also controls its image bytes and can write a matching statement. BuildKit writes an empty `subject` in its statements, so the statement does not name the image; an empty `subject` is accepted. The binding comes from the attestation manifest and the revision check above. Binding provenance to a signature is a follow-up.
- **Docker Hub blobs are checked by HEAD only.** A blob read on Docker Hub redirects to a CDN host that cannot be pinned, so the copier does not follow it. On ghcr.io, `push-oci` reads every blob back and hashes it before any manifest or tag is written. The only redirect it follows is a blob GET to `pkg-containers.githubusercontent.com`, and that request carries no `Authorization` header. A corrupt blob on Docker Hub is therefore not detected by the copier.
- **`sha-<revision>` is a mutable tag.** A rerun with another archive moves it, and the copier reports that. Consumers must pin the digest that `push-oci` writes as `digest=` to `$GITHUB_OUTPUT`, not the tag.
