# efekt

An experimental effect system for Rust, inspired by Effect TS, ZIO and Granule, with optional
formal verification through [Verus](https://github.com/verus-lang/verus).

The repository currently contains only the development environment and an empty workspace.

Nix provides the tools, Cargo manages the workspace, and Verus is needed only to check proofs.

## Setup

You need Git, [Nix](https://nixos.org/download/) with flakes enabled,
[direnv](https://direnv.net/) and [nix-direnv](https://github.com/nix-community/nix-direnv). You do
not need rustup.

On NixOS, this configures everything except Git:

```nix
{
  nix.settings.experimental-features = [ "nix-command" "flakes" ];
  programs.direnv.enable = true;
}
```

On other systems:

1. Add `experimental-features = nix-command flakes` to `~/.config/nix/nix.conf`.
2. Run `nix profile install nixpkgs#direnv nixpkgs#nix-direnv`.
3. Add `source $HOME/.nix-profile/share/nix-direnv/direnvrc` to `~/.config/direnv/direnvrc`.
4. [Hook direnv into your shell](https://direnv.net/docs/hook.html).

Then, from the repository root:

```sh
direnv allow
cargo test --workspace
```

## Environments

| Environment    | Contents                                         | Enter manually               |
| -------------- | ------------------------------------------------ | ---------------------------- |
| `default`      | Rust toolchain, Cargo tools and Nix linters      | `nix develop`                |
| `verification` | Everything in `default`, plus Verus and its Z3   | `nix develop .#verification` |

direnv picks the environment from the directory you are in:

- The repository root uses `default`.
- `verification/` uses `verification`. Run `direnv allow` there once.

To use the verification environment everywhere, change the root `.envrc` to
`use flake .#verification`, run `direnv allow` again, and leave that change uncommitted.

## Cargo commands

```sh
cargo check --workspace
cargo build --workspace
cargo test --workspace
cargo nextest run --workspace
cargo test --doc --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
cargo expand -p efekt
cargo llvm-cov
cargo deny check
cargo hack check --feature-powerset
```

`nix flake check` runs the Nix linters, the formatting, Clippy and test checks, and the Verus smoke
test. It downloads the Verus toolchain the first time. `nix fmt` formats the Nix files.

## Verification

`verification/smoke-test` is a separate Cargo workspace with its own lockfile, so neither Verus nor
its `vstd` library enters the dependency graph of the main crates. In the verification environment:

```sh
cd verification/smoke-test
cargo verus verify
```

The first run also verifies `vstd`, which takes 30 seconds or more. `cargo verus focus` skips
dependencies.

The `invalid-postcondition` feature adds a function with a false postcondition. This command must
fail with `postcondition not satisfied`:

```sh
cargo verus focus --features invalid-postcondition
```

To verify another crate, depend on the same `vstd` version and add this to its `Cargo.toml`:

```toml
[package.metadata.verus]
verify = true
```

Verus requires its own Rust version. The `verus` and `cargo verus` commands use that compiler
internally, while `rustc` and every other Cargo command keep using the version in
`rust-toolchain.toml`.

## Updating

### Rust

1. Set `channel` in `rust-toolchain.toml` to the new stable release.
2. Run `nix flake update rust-overlay` if the locked overlay does not know that release yet.
3. Run `nix flake check`.

### Verus

1. Choose a stable (not rolling) [release](https://github.com/verus-lang/verus/releases).
2. In `nix/verus.nix`, set `version` and copy the three `sha256:` digests from the release page.
3. Set `rustVersion` to the channel in that release's `rust-toolchain.toml`. The build fails if they
   differ.
4. In `verification/smoke-test/Cargo.toml`, set `vstd` to the version that
   `cargo verus toolchain list` prints for the release.
5. Run `cargo verus verify` in `verification/smoke-test` to update its lockfile.
6. Run `nix flake check`, which also confirms that Verus and `vstd` match.

Keep `rust-version` in the root `Cargo.toml` no newer than the Verus compiler, so that Verus can
build the workspace.

### Other tools

Run `nix flake update nixpkgs`.

## Platform notes

- `x86_64-linux` is tested. `aarch64-linux` and `aarch64-darwin` are configured, but have only been
  evaluated, not built or run.
- Intel Macs are not supported, because nixpkgs no longer supports `x86_64-darwin`.
- Verus comes from the official release binaries, because nixpkgs does not package it and its Z3
  is a version that Verus does not accept.
- `cargo verus fmt` does not work, because `verusfmt` is not included. `cargo fmt` works but leaves
  code inside `verus!` unformatted.
- `cargo flamegraph` on Linux needs `kernel.perf_event_paranoid` to be `2` or lower.
- `cargo deny check` downloads the RustSec advisory database, so it is not part of
  `nix flake check`.
