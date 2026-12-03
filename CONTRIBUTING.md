# Contributing

## Toolchain

Use [`pixi`](https://pixi.sh/) for a reproducible environment including a Rust toolchain.

## Building

```bash
cargo build --release
./target/release/igvlink --help
```

The `dist` profile (`cargo build --profile dist`) creates a release optimized, stripped binary for distribution.

## Mandatory Pre-submission Checks

All must pass before a change is submitted:

```bash
cargo build --release
cargo test --all --no-fail-fast --verbose
cargo fmt -- --check
cargo clippy --all-targets --all-features -- -D warnings
```

Equivalent pixi tasks:

```bash
pixi run build
pixi run test
pixi run fmt-check
pixi run lint
```

## Releasing

1. Set the version in `Cargo.toml`, commit, and push to `main`.
2. Push a tag of the bare version, such as `0.1.0`.

The publish workflow then:

- tests the tag and publishes the crate to crates.io as a trusted publisher
- creates the GitHub release and attaches binaries
- updates `igvlink.rb` in [clintval/homebrew-igvlink](https://github.com/clintval/homebrew-igvlink) with the new tag and checksum

The bioconda bot opens a pull request to [bioconda-recipes](https://github.com/bioconda/bioconda-recipes) for each new release.
The recipe lives at [recipes/igvlink](https://github.com/bioconda/bioconda-recipes/tree/master/recipes/igvlink).

The checksum of a release's source archive is:

```bash
curl -sL "https://github.com/clintval/igvlink/archive/refs/tags/$VERSION.tar.gz" | shasum -a 256
```
