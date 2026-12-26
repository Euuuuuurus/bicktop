# Third-party notices

Bicktop V3 has no separately distributed native runtime or vendored source
tree. The release contains the statically linked Microsoft Rust `windows` crate
bindings and the Rust standard library as recorded in `Cargo.lock` and the
build metadata. Their upstream license texts remain available from their
published crates and the Rust toolchain.

The former optional terminal core was removed before V3. Release packages must
not contain its shared library, sidecar hash, or source license.
