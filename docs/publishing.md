# Publishing runtime-reliability-kit

Packaging is separate from publishing. No workflow or packaging script uploads to crates.io or npm. The `Package readiness` workflow produces downloadable artifacts and tests them. Run it on the exact revision intended for release and require every job to pass.

## Rust distribution

This remains a workspace: 9 component crates and one unified CLI. Each root dependency has an exact registry version as well as a local path. The component archives include the integrated CLI adapters. Do not substitute an older registry release with the same name unless its source contains those adapters. Cargo 1.100.1 supports packaging the complete workspace using a temporary local registry, so preparation does not require publishing components first.

```bash
bash scripts/check.sh
bash scripts/package-crates.sh
```

For an uncommitted review checkout, explicitly add `--allow-dirty` to the packaging script. Release artifacts should come from a clean, reviewed commit. Archives are under `target/package/`. Cargo verifies each archive by unpacking and compiling it; the additional Python check verifies versions, source inclusion, licenses, and removal of local paths from registry manifests. Python 3.11+ is required for the metadata check.

### Publish later, in order

Before publishing, authenticate to crates.io and check name ownership and whether the exact versions already exist. Package preparation does not reserve registry names. If a version exists with different source, bump the component version and its exact root requirement rather than reusing it; update `release.json` and regenerate the lockfile. Published crate versions are immutable. Review the packaged source, not only a matching version number.

The following commands **publish** and are for your later manual use only. Publish each component, wait for it to become available in the registry, then publish the root kit:

```bash
cargo publish --locked -p cordon-budget
cargo publish --locked -p fallback-lint
cargo publish --locked -p epoch-envelope
cargo publish --locked -p lease-lint
cargo publish --locked -p lease-sentry
cargo publish --locked -p quiescence-proof
cargo publish --locked -p rearm-audit
cargo publish --locked -p effect-pair
cargo publish --locked -p monitor-seal
cargo publish --locked -p runtime-reliability-kit
```

After publishing, test `cargo install --locked --version 0.1.0 runtime-reliability-kit` in a fresh environment. A dry run of the root alone requires its components to be available from crates.io; use workspace packaging for prepublication validation.

## npm distribution

Public package: `@nicholas-ruest/runtime-reliability-kit`. Verify you control the npm scope before publishing. Five optional native packages carry compiled executables:

| Package suffix | Rust target | Native build runner |
|---|---|---|
| `linux-x64` | `x86_64-unknown-linux-gnu` | `ubuntu-24.04` |
| `linux-arm64` | `aarch64-unknown-linux-gnu` | `ubuntu-24.04-arm` |
| `darwin-x64` | `x86_64-apple-darwin` | `macos-15-intel` |
| `darwin-arm64` | `aarch64-apple-darwin` | `macos-15` |
| `win32-x64` | `x86_64-pc-windows-msvc` | `windows-2022` |

The Linux packages require glibc (built on Ubuntu 24.04, glibc 2.39). Alpine/musl, older glibc, Windows ARM64, and other targets are not part of this binary matrix. Node.js 22+ is required. macOS and Windows binaries are not code-signed or notarized by this workflow.

The main package has a small Node launcher, exact-version optional dependencies, and no install script. npm selects the platform package using OS/CPU/libc metadata. The launcher checks platform support and version alignment, then executes the binary without a shell. Users do not need Cargo. This is not a JavaScript API or WASM build.

### Prepare locally (Linux x64 example)

```bash
cargo build --release --locked --target x86_64-unknown-linux-gnu -p runtime-reliability-kit
node scripts/package-npm.cjs linux-x64
node scripts/test-npm.cjs
```

Use the corresponding target/platform on other native runners. Packaging intentionally refuses to overwrite an existing `dist/<platform>/`; move previous output aside before rebuilding. The script checks the executable version, includes license notices, packs the native and launcher packages, and writes SHA-256 hashes to `artifacts.json`. The smoke test installs the actual tarballs into a fresh directory with install scripts disabled and network access disabled, checks all tool help routes, compares arguments and errors against the native binary, and checks missing/mismatched native packages.

The workflow creates one `crates` artifact and five `npm-<platform>` artifacts. The final assembly job verifies hashes and revision agreement, checks that every launcher file is byte-identical (allowing Windows to omit the Unix executable bit), and creates a single `release-bundle` artifact. Download this bundle from the passing workflow run; it contains every crate archive, all five native npm packages, one launcher, SHA256SUMS, and this guide. Each npm artifact includes a platform tarball, a copy of the launcher tarball, and `artifacts.json`. Use the Linux x64 launcher from the assembled bundle; it retains the executable bit. Every candidate launcher’s file names and bytes are compared before assembly. Keep the revision and hashes with your release record. CI artifact retention is temporary; download the files you intend to publish.

### Publish later

Authenticate to npm and check that the scope/package names and version are available. Inspect contents with `npm pack --dry-run` from `npm/` and inspect the prepared native tarballs. Publish the five native tarballs before publishing **one** launcher tarball. Run each command explicitly against a reviewed filename; do not publish every duplicate launcher from all artifacts.

```bash
# Examples only: replace these paths with downloaded, reviewed artifacts.
npm publish ./native-platform-package.tgz --access public
# Repeat for the other four native packages, then:
npm publish ./launcher-package.tgz --access public
```

Then test a fresh global installation and `npx @nicholas-ruest/runtime-reliability-kit@0.1.0 --help` on each supported platform. No publishing credentials are required by the build workflows.

## Version updates and recovery

Keep the root Cargo version, npm launcher version, and all five exact optional dependency versions aligned. Native manifests are generated from the launcher metadata. Component versions are independent: update each changed component and its `release.json` entry plus root dependency constraint. Regenerate `Cargo.lock` with Cargo and rerun all checks.

Do not replace an already published version with different bytes. For a broken release, publish a corrected new version and direct users to a known-good version while preparing it. Review crates.io yanking and npm deprecation separately when appropriate; neither is performed automatically.
